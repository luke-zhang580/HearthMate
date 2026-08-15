/**
 * 战棋官方模拟 Worker：卡牌懒加载一次，按 job 跑 simulateBattle。
 * 消息协议：{ type:'run', jobId, battleInfo, cachePath } → { jobId, result }
 */

import { parentPort } from 'node:worker_threads';
import * as fs from 'node:fs';
import { AllCardsService } from '@firestone-hs/reference-data';
import { simulateBattle } from '@firestone-hs/simulate-bgs-battle';
import { CardsData } from '@firestone-hs/simulate-bgs-battle/dist/cards/cards-data';
import type { BgsBattleInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-battle-info';
import type { SimulationResult } from '@firestone-hs/simulate-bgs-battle/dist/simulation-result';
import type { SimResult } from './bgSim';
import { writeFileAtomic } from './fsSafe';

if (!parentPort) {
  throw new Error('bgSimPro.worker 必须在 worker_threads 中运行');
}

let cards: AllCardsService | null = null;
let cardsData: CardsData | null = null;
let initPromise: Promise<boolean> | null = null;
let chain: Promise<void> = Promise.resolve();
const CARDS_CACHE_TTL_MS = 7 * 24 * 60 * 60 * 1000;

async function loadCards(cachePath: string): Promise<boolean> {
  if (cards && cards.getCards()?.length) return true;
  const svc = new AllCardsService();
  let staleCards: unknown[] | null = null;
  try {
    if (cachePath && fs.existsSync(cachePath)) {
      const parsed = JSON.parse(fs.readFileSync(cachePath, 'utf8')) as
        | unknown[]
        | { version?: number; fetchedAt?: number; cards?: unknown[] };
      const raw = Array.isArray(parsed) ? parsed : parsed.cards;
      const fetchedAt = Array.isArray(parsed)
        ? fs.statSync(cachePath).mtimeMs
        : Number(parsed.fetchedAt ?? 0);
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
        return true;
      }
    }
  } catch (e) {
    console.warn('[bgSimPro.worker] cache read failed', e);
  }
  try {
    await svc.initializeCardsDb();
    const all = svc.getCards();
    if (!all?.length) return false;
    cards = svc;
    cardsData = new CardsData(cards, false);
    cardsData.inititialize();
    try {
      // 原子写（内部会建目录）：防中途崩溃留下半截 JSON 毒化缓存
      writeFileAtomic(
        cachePath,
        JSON.stringify({ version: 1, fetchedAt: Date.now(), cards: all }),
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
        return true;
      } catch (fallbackErr) {
        console.warn('[bgSimPro.worker] stale cache fallback failed', fallbackErr);
      }
    }
    return false;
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
  };
}

function runSim(battleInfo: BgsBattleInfo): SimResult | null {
  if (!cards || !cardsData) return null;
  cardsData.inititialize(
    battleInfo.gameState?.validTribes ?? battleInfo.options?.validTribes,
    battleInfo.gameState?.anomalies ?? [],
  );
  const it = simulateBattle(battleInfo, cards, cardsData);
  let step = it.next();
  while (!step.done) step = it.next();
  const iters = battleInfo.options?.numberOfSimulations ?? 2000;
  return toSimResult(step.value, iters);
}

parentPort.on(
  'message',
  (msg: { type: string; jobId: number; battleInfo: BgsBattleInfo; cachePath: string }) => {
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
          if (!initPromise) initPromise = loadCards(msg.cachePath);
          else if (!cards) initPromise = loadCards(msg.cachePath);
          const ok = await initPromise;
          if (!ok) {
            reply(null);
            return;
          }
          reply(runSim(msg.battleInfo));
        } catch (e) {
          console.warn('[bgSimPro.worker] run failed', e);
          reply(null);
        }
      })
      .catch((e) => {
        console.warn('[bgSimPro.worker] chain failed', e);
        reply(null);
      });
  },
);
