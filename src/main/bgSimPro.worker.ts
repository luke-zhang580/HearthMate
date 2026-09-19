/**
 * 战棋官方模拟 Worker：卡牌懒加载一次，按 job 跑 simulateBattle。
 * 消息协议：
 * - { type:'run', jobId, battleInfo, cachePath } → { jobId, result }
 * - { type:'warm', cachePath } → { type:'warm', cardIds } 并在后台预载卡库（B6）
 */

import { parentPort } from 'node:worker_threads';
import * as fs from 'node:fs';
import { AllCardsService } from '@firestone-hs/reference-data';
import { simulateBattle } from '@firestone-hs/simulate-bgs-battle';
import { CardsData } from '@firestone-hs/simulate-bgs-battle/dist/cards/cards-data';
import { cardMappings } from '@firestone-hs/simulate-bgs-battle/dist/cards/impl/_card-mappings';
import type { BgsBattleInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-battle-info';
import type { SimulationResult } from '@firestone-hs/simulate-bgs-battle/dist/simulation-result';
import { BG_SIM_CARDS_TTL_MS, bgSimCardsNeedRefresh } from './bgSimCards';
import { summarizeOutcomeSamples, type BgSimSample } from './bgSimSample';
import type { SimResult } from './bgSim';
import { writeFileAtomic } from './fsSafe';

if (!parentPort) {
  throw new Error('bgSimPro.worker 必须在 worker_threads 中运行');
}

let cards: AllCardsService | null = null;
let cardsData: CardsData | null = null;
let initPromise: Promise<boolean> | null = null;
let chain: Promise<void> = Promise.resolve();
const CARDS_CACHE_TTL_MS = BG_SIM_CARDS_TTL_MS;
let cardsFetchedAt = 0;
let cardsStale = false;
let lastRefreshAttempt = 0;

function cardsNeedRefresh(now = Date.now()): boolean {
  return bgSimCardsNeedRefresh({
    hasCards: Boolean(cards?.getCards()?.length),
    fetchedAt: cardsFetchedAt,
    stale: cardsStale,
    lastAttempt: lastRefreshAttempt,
    now,
  });
}

async function loadCards(cachePath: string): Promise<boolean> {
  const previous =
    cards && cardsData && cards.getCards()?.length
      ? { cards, cardsData, cardsFetchedAt, cardsStale }
      : null;
  if (previous && !cardsNeedRefresh()) return true;
  lastRefreshAttempt = Date.now();
  const keepPrevious = (): boolean => {
    if (!previous) return false;
    cards = previous.cards;
    cardsData = previous.cardsData;
    cardsFetchedAt = previous.cardsFetchedAt;
    cardsStale = true;
    return true;
  };
  const svc = new AllCardsService();
  let staleCards: unknown[] | null = null;
  let diskFetchedAt = 0;
  try {
    if (cachePath && fs.existsSync(cachePath)) {
      const parsed = JSON.parse(fs.readFileSync(cachePath, 'utf8')) as
        unknown[] | { version?: number; fetchedAt?: number; cards?: unknown[] };
      const raw = Array.isArray(parsed) ? parsed : parsed.cards;
      const fetchedAt = Array.isArray(parsed)
        ? fs.statSync(cachePath).mtimeMs
        : Number(parsed.fetchedAt ?? 0);
      if (Number.isFinite(fetchedAt) && fetchedAt > 0) diskFetchedAt = fetchedAt;
      if (Array.isArray(raw) && raw.length > 0) {
        staleCards = raw;
      }
      if (
        staleCards &&
        Number.isFinite(fetchedAt) &&
        fetchedAt > 0 &&
        fetchedAt <= Date.now() + 5 * 60_000 &&
        Date.now() - fetchedAt <= CARDS_CACHE_TTL_MS
      ) {
        svc.initializeCardsDbFromCards(
          staleCards as Parameters<AllCardsService['initializeCardsDbFromCards']>[0],
        );
        cards = svc;
        cardsData = new CardsData(cards, false);
        cardsData.inititialize();
        cardsFetchedAt = fetchedAt;
        cardsStale = false;
        return true;
      }
    }
  } catch (e) {
    console.warn('[bgSimPro.worker] cache read failed', e);
  }
  try {
    await svc.initializeCardsDb();
    const all = svc.getCards();
    if (!all?.length) return keepPrevious();
    cards = svc;
    cardsData = new CardsData(cards, false);
    cardsData.inititialize();
    cardsFetchedAt = Date.now();
    cardsStale = false;
    try {
      // 原子写（内部会建目录）：防中途崩溃留下半截 JSON 毒化缓存
      writeFileAtomic(
        cachePath,
        JSON.stringify({ version: 1, fetchedAt: cardsFetchedAt, cards: all }),
      );
    } catch (e) {
      console.warn('[bgSimPro.worker] cache write failed', e);
    }
    return true;
  } catch (e) {
    console.warn('[bgSimPro.worker] initializeCardsDb failed', e);
    // 网络失败时允许使用已验证的陈旧缓存，避免 pro 引擎完全不可用。
    if (staleCards) {
      try {
        svc.initializeCardsDbFromCards(
          staleCards as Parameters<AllCardsService['initializeCardsDbFromCards']>[0],
        );
        cards = svc;
        cardsData = new CardsData(cards, false);
        cardsData.inititialize();
        cardsFetchedAt = diskFetchedAt || Date.now();
        cardsStale = true;
        return true;
      } catch (fallbackErr) {
        console.warn('[bgSimPro.worker] stale cache fallback failed', fallbackErr);
      }
    }
    return keepPrevious();
  }
}

function toSimResult(r: SimulationResult | null | undefined, iterations: number): SimResult | null {
  if (!r) return null;
  const won = r.won ?? 0;
  const tied = r.tied ?? 0;
  const lost = r.lost ?? 0;
  const total = won + tied + lost;
  return {
    win: won,
    tie: tied,
    loss: lost,
    avgDmgDealt: r.averageDamageWon ?? 0,
    avgDmgTaken: r.averageDamageLost ?? 0,
    minDmgDealt: r.damageWonRange?.min ?? 0,
    maxDmgDealt: r.damageWonRange?.max ?? 0,
    minDmgTaken: r.damageLostRange?.min ?? 0,
    maxDmgTaken: r.damageLostRange?.max ?? 0,
    lethalWin: r.wonLethal ?? 0,
    lethalLoss: r.lostLethal ?? 0,
    iterations: total > 0 ? total : iterations,
    // 官方引擎结果标记；主进程 settle 时亦会归一，双保险
    engine: 'pro',
    ...(cardsFetchedAt ? { cardsFetchedAt } : {}),
    ...(cardsStale ? { cardsStale: true } : {}),
    // 样本压成扁平步骤表：GameSample 的每个动作都挂着双方完整盘面快照，整份出 worker
    // 就是几百 KB，而且每帧广播都要 stringify
    ...((): { sample?: BgSimSample } => {
      const sample = summarizeOutcomeSamples(r.outcomeSamples, { won, lost, tied });
      return sample ? { sample } : {};
    })(),
  };
}

/**
 * B6：cardsData 建池缓存键。`CardsData.inititialize` 会按 validTribes / anomalies
 * 重建整套随从池（每次任务都重建一遍，纯属重复劳动）；同一局里这两项几乎不变。
 * 卡库对象换了也必须重建，故键里带上卡库抓取时刻。
 */
let cardsDataKey: string | null = null;

function cardsDataCacheKey(battleInfo: BgsBattleInfo): string {
  const tribes = battleInfo.gameState?.validTribes ?? battleInfo.options?.validTribes ?? [];
  const anomalies = battleInfo.gameState?.anomalies ?? [];
  return `${cardsFetchedAt}|${[...tribes].sort((a, b) => a - b).join(',')}|${[...anomalies].sort().join(',')}`;
}

/** B6：已被主进程作废的任务；生成器每个中间结果处检查一次即可提前收工 */
const cancelledJobs = new Set<number>();

function runSim(jobId: number, battleInfo: BgsBattleInfo): SimResult | null {
  if (!cards || !cardsData) return null;
  const key = cardsDataCacheKey(battleInfo);
  if (key !== cardsDataKey) {
    cardsData.inititialize(
      battleInfo.gameState?.validTribes ?? battleInfo.options?.validTribes,
      battleInfo.gameState?.anomalies ?? [],
    );
    cardsDataKey = key;
  }
  const it = simulateBattle(battleInfo, cards, cardsData);
  let step = it.next();
  while (!step.done) {
    // B6：以前是同步把生成器驱动到底，作废的任务照样跑满 2000 次。
    // 引擎在 intermediateResults 处 yield，这里正好作为取消检查点。
    if (cancelledJobs.has(jobId)) {
      it.return?.(undefined as never);
      return null;
    }
    step = it.next();
  }
  const iters = battleInfo.options?.numberOfSimulations ?? 2000;
  return toSimResult(step.value, iters);
}

/**
 * B6：卡库 7 天 TTL 到期后的刷新不再挤在战斗任务里。
 * 旧实现让「该刷新了」的那一场战斗去等一次网络拉取（断网时还要等超时），
 * 而陈旧卡库照样能算。现在过期只排一次空闲刷新，本场战斗直接用手上的卡库。
 */
let idleRefreshTimer: ReturnType<typeof setTimeout> | null = null;
const IDLE_REFRESH_DELAY_MS = 5000;

function scheduleIdleCardsRefresh(cachePath: string): void {
  if (idleRefreshTimer) return;
  idleRefreshTimer = setTimeout(() => {
    idleRefreshTimer = null;
    chain = chain
      .then(async () => {
        if (!cardsNeedRefresh()) return;
        initPromise = loadCards(cachePath);
        await initPromise;
      })
      .catch((e) => {
        console.warn('[bgSimPro.worker] idle refresh failed', e);
      });
  }, IDLE_REFRESH_DELAY_MS);
  idleRefreshTimer.unref?.();
}

parentPort.on(
  'message',
  (msg: { type: string; jobId: number; battleInfo: BgsBattleInfo; cachePath: string }) => {
    // B2 / B6 预热：卡表键集与线程/卡库都无关，立即回帧（不进作业链，不阻塞第一场战斗），
    // 随后把卡库加载排到链尾，让真正的第一场战斗不必再等 1.0–1.2 s 冷启动。
    if (msg.type === 'warm') {
      parentPort!.postMessage({ type: 'warm', cardIds: Object.keys(cardMappings) });
      chain = chain
        .then(async () => {
          if (!cardsNeedRefresh() && cards) return;
          initPromise = loadCards(msg.cachePath);
          await initPromise;
        })
        .catch((e) => {
          console.warn('[bgSimPro.worker] warm failed', e);
        });
      return;
    }
    // B6：作废通知。排队中的任务由主进程自行出队，这里只负责让**正在跑**的生成器提前收工。
    if (msg.type === 'cancel') {
      cancelledJobs.add(msg.jobId);
      // 有界：只保留最近若干个，防单局累积
      if (cancelledJobs.size > 64) {
        const oldest = cancelledJobs.values().next().value;
        if (oldest !== undefined) cancelledJobs.delete(oldest);
      }
      return;
    }
    const reply = (result: SimResult | null) => {
      parentPort!.postMessage({ jobId: msg.jobId, result });
    };
    // 串行化：避免重叠 run 同时改 cardsData
    chain = chain
      .then(async () => {
        try {
          if (msg.type !== 'run') {
            reply(null);
            return;
          }
          if (!cards || !initPromise) {
            // 手上没有可用卡库：只能等这一次加载
            initPromise = loadCards(msg.cachePath);
          } else if (cardsNeedRefresh()) {
            // 有卡库但已过期：本场战斗照常用它，刷新挪到空闲期（B6）
            scheduleIdleCardsRefresh(msg.cachePath);
          }
          const ok = await initPromise;
          if (!ok) {
            reply(null);
            return;
          }
          reply(runSim(msg.jobId, msg.battleInfo));
        } catch (e) {
          console.warn('[bgSimPro.worker] run failed', e);
          reply(null);
        } finally {
          cancelledJobs.delete(msg.jobId);
        }
      })
      .catch((e) => {
        console.warn('[bgSimPro.worker] chain failed', e);
        reply(null);
      });
  },
);
