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
 */

import { Worker } from 'node:worker_threads';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { BoardEntity } from '@firestone-hs/simulate-bgs-battle/dist/board-entity';
import type { BgsBattleInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-battle-info';
import type { BgsBoardInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-board-info';
import type { BgsPlayerEntity } from '@firestone-hs/simulate-bgs-battle/dist/bgs-player-entity';
import type { SimMinion, SimResult } from './bgSim';

const DEFAULT_ITERS = 2000;
/** 缺省英雄（无英雄快照时占位；英雄技能/任务未建模） */
const DEFAULT_HERO = 'TB_BaconShop_HERO_08';
const DEFAULT_HP = 40;
const CARDS_CACHE_NAME = 'firestone-cards-enUS.json';

export interface SimProContext {
  myHero?: string;
  oppHero?: string;
  myTier?: number;
  oppTier?: number;
}

let cacheDir = path.join(process.cwd(), '.hm-bg-sim-cache');
/** 默认关闭：避免单测里 tracker 无意义拉卡/起 worker；main 启动时开启 */
let proEnabled = false;
let shuttingDown = false;
let nextJobId = 0;
/** 当前生效任务 id；更新时旧任务结果丢弃 */
let activeJobId = 0;
let worker: Worker | null = null;
let workerBusy = false;
let queued: {
  jobId: number;
  battleInfo: BgsBattleInfo;
  resolve: (r: SimResult | null) => void;
} | null = null;
const inflight = new Map<number, (r: SimResult | null) => void>();

/** 由 main 在启动时注入 userData/cards，便于与 CardsDb 同目录缓存 */
export function setBgSimProCacheDir(dir: string): void {
  cacheDir = dir;
}

export function setBgSimProEnabled(on: boolean): void {
  proEnabled = on;
}

export function getBgSimProCardsCachePath(): string {
  return path.join(cacheDir, CARDS_CACHE_NAME);
}

/**
 * SimMinion → BoardEntity。
 * 快照仅有基础关键词；缺省 enchantments=[]、friendly、entityId。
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
    enchantments: [],
    friendly,
    taunt: !!m.taunt,
    divineShield: !!m.divineShield,
    // 日志侧把 VENOMOUS 折叠为 poisonous；官方引擎二者皆可秒杀
    poisonous: !!m.poisonous,
    venomous: !!m.poisonous,
    reborn: !!m.reborn,
    windfury: !!m.windfury,
    definitelyDead: false,
    stealth: false,
    cleave: false,
    tavernTier: Math.max(1, (m.cost ?? 0) | 0) || 1,
  };
}

function buildPlayer(
  heroCardId: string | undefined,
  tier: number,
  friendly: boolean,
): BgsPlayerEntity {
  return {
    cardId: heroCardId && heroCardId.length > 0 ? heroCardId : DEFAULT_HERO,
    hpLeft: DEFAULT_HP,
    tavernTier: Math.max(1, tier | 0) || 1,
    heroPowers: [],
    questEntities: [],
    friendly,
    globalInfo: {},
  };
}

function buildBoard(
  minions: SimMinion[],
  heroCardId: string | undefined,
  tier: number,
  friendly: boolean,
  idStart: number,
): { board: BgsBoardInfo; nextId: number } {
  let id = idStart;
  const board: BoardEntity[] = [];
  for (const m of minions) {
    if ((m.health | 0) <= 0) continue;
    board.push(simMinionToBoardEntity(m, id++, friendly));
  }
  return {
    board: {
      player: buildPlayer(heroCardId, tier, friendly),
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
  const my = buildBoard(mine, ctx.myHero, ctx.myTier ?? 1, true, 1);
  const their = buildBoard(opp, ctx.oppHero, ctx.oppTier ?? 1, false, my.nextId);
  return {
    playerBoard: my.board,
    opponentBoard: their.board,
    options: {
      numberOfSimulations: Math.max(1, iterations | 0),
      skipInfoLogs: true,
      includeOutcomeSamples: false,
      intermediateResults: 0,
      hideMaxSimulationDurationWarning: true,
      maxAcceptableDuration: 60_000,
    },
    gameState: {
      currentTurn: 1,
      anomalies: [],
    },
  };
}

function ensureWorker(): Worker {
  if (worker) return worker;
  shuttingDown = false;
  const workerPath = path.join(__dirname, 'bgSimPro.worker.js');
  worker = new Worker(workerPath);
  worker.on('message', (msg: { jobId: number; result: SimResult | null }) => {
    const resolve = inflight.get(msg.jobId);
    inflight.delete(msg.jobId);
    workerBusy = false;
    if (resolve) {
      // 已被更新的任务：丢弃结果
      if (msg.jobId !== activeJobId) resolve(null);
      else resolve(msg.result);
    }
    flushQueue();
  });
  worker.on('error', (err) => {
    console.warn('[bgSimPro] worker error', err);
    for (const [, resolve] of inflight) resolve(null);
    inflight.clear();
    workerBusy = false;
    worker = null;
    if (queued) {
      queued.resolve(null);
      queued = null;
    }
  });
  worker.on('exit', (code) => {
    if (!shuttingDown && code !== 0) console.warn('[bgSimPro] worker exit', code);
    worker = null;
    workerBusy = false;
  });
  return worker;
}

function flushQueue(): void {
  if (workerBusy || !queued) return;
  const job = queued;
  queued = null;
  dispatch(job.jobId, job.battleInfo, job.resolve);
}

function dispatch(
  jobId: number,
  battleInfo: BgsBattleInfo,
  resolve: (r: SimResult | null) => void,
): void {
  try {
    const w = ensureWorker();
    workerBusy = true;
    inflight.set(jobId, resolve);
    w.postMessage({
      type: 'run',
      jobId,
      battleInfo,
      cachePath: getBgSimProCardsCachePath(),
    });
  } catch (e) {
    console.warn('[bgSimPro] dispatch failed', e);
    resolve(null);
    workerBusy = false;
  }
}

/**
 * 官方引擎模拟。失败 / 丢弃旧任务 → null。
 * 默认 2000 次；在 worker_threads 中执行。
 */
export function simulateBattlePro(
  mine: SimMinion[],
  opp: SimMinion[],
  ctx: SimProContext = {},
  iterations: number = DEFAULT_ITERS,
): Promise<SimResult | null> {
  if (!proEnabled) return Promise.resolve(null);
  return new Promise((resolve) => {
    try {
      const jobId = ++nextJobId;
      activeJobId = jobId;
      const battleInfo = buildBattleInfo(mine, opp, ctx, iterations);

      if (workerBusy) {
        // 丢弃排队中的旧任务
        if (queued) queued.resolve(null);
        queued = { jobId, battleInfo, resolve };
        return;
      }
      dispatch(jobId, battleInfo, resolve);
    } catch (e) {
      console.warn('[bgSimPro] simulateBattlePro', e);
      resolve(null);
    }
  });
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
      const arr = JSON.parse(raw) as unknown[];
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
    fs.mkdirSync(path.dirname(cachePath), { recursive: true });
    fs.writeFileSync(cachePath, JSON.stringify(all));
    return true;
  } catch (e) {
    console.warn('[bgSimPro] ensureBgSimProCards failed', e);
    return false;
  }
}

/** 测试结束后可关闭 worker，避免挂起 */
export async function shutdownBgSimPro(): Promise<void> {
  shuttingDown = true;
  activeJobId = 0;
  if (queued) {
    queued.resolve(null);
    queued = null;
  }
  for (const [, resolve] of inflight) resolve(null);
  inflight.clear();
  if (worker) {
    const w = worker;
    worker = null;
    await w.terminate();
  }
  workerBusy = false;
}
