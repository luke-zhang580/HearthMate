/**
 * 战棋站位搜索：小盘全排列，大盘邻位交换。
 * 用同一套 simulate 函数，不另造胜率公式。
 */
import type { SimMinion } from './bgSim';

export interface BgPosSearchResult {
  mine: SimMinion[];
  win: number;
  tie: number;
  loss: number;
  tries: number;
}

function score(r: { win: number; tie: number; loss: number }): number {
  return r.win * 2 + r.tie - r.loss;
}

function cloneBoard(board: readonly SimMinion[]): SimMinion[] {
  return board.map((m) => ({ ...m }));
}

function permute<T>(items: readonly T[]): T[][] {
  if (items.length <= 1) return [items.slice()];
  const out: T[][] = [];
  const walk = (cur: T[], rest: T[]) => {
    if (rest.length === 0) {
      out.push(cur);
      return;
    }
    for (let i = 0; i < rest.length; i++) {
      walk([...cur, rest[i]!], [...rest.slice(0, i), ...rest.slice(i + 1)]);
    }
  };
  walk([], items.slice());
  return out;
}

export function searchBestBgLineup(
  mine: readonly SimMinion[],
  opp: readonly SimMinion[],
  simulate: (mine: SimMinion[], opp: SimMinion[]) => { win: number; tie: number; loss: number },
  opts?: { maxFullPermute?: number; hillPasses?: number },
): BgPosSearchResult | null {
  if (mine.length === 0 || opp.length === 0) return null;
  const maxFull = opts?.maxFullPermute ?? 5;
  const hillPasses = opts?.hillPasses ?? 3;
  const oppBoard = cloneBoard(opp);
  let bestMine = cloneBoard(mine);
  let best = simulate(bestMine, oppBoard);
  let tries = 1;

  if (mine.length <= maxFull) {
    for (const order of permute(mine)) {
      const r = simulate(order, oppBoard);
      tries++;
      if (score(r) > score(best)) {
        best = r;
        bestMine = order;
      }
    }
  } else {
    const cur = cloneBoard(mine);
    for (let pass = 0; pass < hillPasses; pass++) {
      let improved = false;
      for (let i = 0; i < cur.length; i++) {
        for (let j = i + 1; j < cur.length; j++) {
          const next = cloneBoard(cur);
          const a = next[i]!;
          next[i] = next[j]!;
          next[j] = a;
          const r = simulate(next, oppBoard);
          tries++;
          if (score(r) > score(best)) {
            best = r;
            bestMine = next;
            for (let k = 0; k < cur.length; k++) cur[k] = next[k]!;
            improved = true;
          }
        }
      }
      if (!improved) break;
    }
  }

  return { mine: bestMine, win: best.win, tie: best.tie, loss: best.loss, tries };
}
