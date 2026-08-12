/**
 * 战棋官方模拟 Worker：卡牌懒加载一次，按 job 跑 simulateBattle。
 * 消息协议：{ type:'run', jobId, battleInfo, cachePath } → { jobId, result }
 */

import { parentPort } from 'node:worker_threads';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { AllCardsService } from '@firestone-hs/reference-data';
import { simulateBattle } from '@firestone-hs/simulate-bgs-battle';
import { CardsData } from '@firestone-hs/simulate-bgs-battle/dist/cards/cards-data';
import type { BgsBattleInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-battle-info';
import type { SimulationResult } from '@firestone-hs/simulate-bgs-battle/dist/simulation-result';
import type { SimResult } from './bgSim';

if (!parentPort) {
  throw new Error('bgSimPro.worker 必须在 worker_threads 中运行');
}

let cards: AllCardsService | null = null;
let cardsData: CardsData | null = null;
let initPromise: Promise<boolean> | null = null;

async function loadCards(cachePath: string): Promise<boolean> {
  if (cards && cards.getCards()?.length) return true;
  const svc = new AllCardsService();
  try {
    if (cachePath && fs.existsSync(cachePath)) {
      const raw = JSON.parse(fs.readFileSync(cachePath, 'utf8')) as unknown[];
      if (Array.isArray(raw) && raw.length > 0) {
        svc.initializeCardsDbFromCards(raw as Parameters<AllCardsService['initializeCardsDbFromCards']>[0]);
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
      fs.mkdirSync(path.dirname(cachePath), { recursive: true });
      fs.writeFileSync(cachePath, JSON.stringify(all));
    } catch (e) {
      console.warn('[bgSimPro.worker] cache write failed', e);
    }
    return true;
  } catch (e) {
    console.warn('[bgSimPro.worker] initializeCardsDb failed', e);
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
    iterations: total > 0 ? total : iterations,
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
    void (async () => {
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
    })();
  },
);
