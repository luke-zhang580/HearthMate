/**
 * 战棋站位搜索：小盘全排列，大盘邻位交换。
 * 用同一套 simulate 函数，不另造胜率公式。
 *
 * 搜索用低迭代 basic 打分挑候选（胜者诅咒：低迭代下最高分往往是噪声赢家），
 * 因此除最佳外还保留 top-K 候选（B-09），由调用方用 pro 引擎复评后定胜负。
 * 排列按需生成（B-16）：不再一次性物化 5! = 120 个数组；主进程可用异步驱动
 * 版本分片让出事件循环，避免 121×80 次模拟同步占满广播节流。
 */
import type { SimMinion } from './bgSim';

export interface BgPosScore {
  win: number;
  tie: number;
  loss: number;
}

export interface BgPosSearchResult {
  mine: SimMinion[];
  win: number;
  tie: number;
  loss: number;
  tries: number;
  /** 分数降序的候选站位（含 mine 本身在首位），供 pro 复评；长度 ≤ opts.topK */
  candidates: SimMinion[][];
}

export interface BgPosSearchOptions {
  maxFullPermute?: number;
  hillPasses?: number;
  /** 保留的候选数（含最佳）；缺省 3 */
  topK?: number;
}

export function bgPosScore(r: BgPosScore): number {
  return r.win * 2 + r.tie - r.loss;
}

type IndexedMinion = SimMinion & { src: number };

function cloneBoard<T extends SimMinion>(board: readonly T[]): T[] {
  return board.map((m) => ({ ...m }));
}

function stampSrc(board: readonly SimMinion[]): IndexedMinion[] {
  return board.map((m, i) => ({ ...m, src: i }));
}

function srcOf(m: SimMinion): number | undefined {
  const src = (m as Partial<IndexedMinion>).src;
  return typeof src === 'number' && Number.isInteger(src) ? src : undefined;
}

/** 原输入下标排列；缺身份时不返回，避免渲染层按 cardId 误拼实例 */
export function lineupSourceOrder(order: readonly SimMinion[]): number[] | undefined {
  const idxs = order.map((m) => srcOf(m));
  if (idxs.some((i) => i == null)) return undefined;
  return idxs as number[];
}

/** 按需生成全排列（Heap 算法，迭代版）；每次 yield 一份新数组 */
export function* permute<T>(items: readonly T[]): Generator<T[]> {
  const n = items.length;
  if (n <= 1) {
    yield items.slice();
    return;
  }
  const cur = items.slice();
  const c = new Array<number>(n).fill(0);
  yield cur.slice();
  let i = 1;
  while (i < n) {
    if (c[i]! < i) {
      const j = i % 2 === 0 ? 0 : c[i]!;
      const tmp = cur[i]!;
      cur[i] = cur[j]!;
      cur[j] = tmp;
      yield cur.slice();
      c[i]!++;
      i = 1;
    } else {
      c[i] = 0;
      i++;
    }
  }
}

function lineupKey(order: readonly SimMinion[]): string {
  return order.map((m, i) => String(srcOf(m) ?? `fallback:${i}:${m.cardId}`)).join('|');
}

/** 候选榜：按分数降序保留 topK 份互不相同的站位 */
class TopK {
  private readonly rows: { order: SimMinion[]; score: number }[] = [];
  constructor(private readonly k: number) {}
  offer(order: readonly SimMinion[], score: number): void {
    const key = lineupKey(order);
    const dup = this.rows.findIndex((r) => lineupKey(r.order) === key);
    if (dup >= 0) {
      if (score > this.rows[dup]!.score) this.rows[dup]!.score = score;
      this.rows.sort((a, b) => b.score - a.score);
      return;
    }
    if (this.rows.length < this.k || score > this.rows[this.rows.length - 1]!.score) {
      this.rows.push({ order: cloneBoard(order), score });
      this.rows.sort((a, b) => b.score - a.score);
      if (this.rows.length > this.k) this.rows.pop();
    }
  }
  list(): SimMinion[][] {
    return this.rows.map((r) => cloneBoard(r.order));
  }
}

/**
 * 搜索步骤生成器：每 yield 一次代表完成了一次 simulate 调用。
 * 同步与异步驱动共用；返回值为最终结果。
 */
function* searchSteps(
  mine: readonly SimMinion[],
  opp: readonly SimMinion[],
  simulate: (mine: SimMinion[], opp: SimMinion[]) => BgPosScore,
  opts?: BgPosSearchOptions,
): Generator<void, BgPosSearchResult | null> {
  if (mine.length === 0 || opp.length === 0) return null;
  const maxFull = opts?.maxFullPermute ?? 5;
  const hillPasses = opts?.hillPasses ?? 3;
  const topK = new TopK(Math.max(1, opts?.topK ?? 3));
  const oppBoard = cloneBoard(opp);
  // 用入参下标钉住实例身份：同卡同身材不同圣盾/附魔不得被 lineupKey 合并（R04）
  const indexed = stampSrc(mine);
  // 全排列与爬山两条分支都只持有入参的克隆，绝不与入参共享对象（B-21）
  let bestMine = cloneBoard(indexed);
  let best = simulate(cloneBoard(bestMine), oppBoard);
  topK.offer(bestMine, bgPosScore(best));
  let tries = 1;
  yield;

  if (mine.length <= maxFull) {
    for (const order of permute(indexed)) {
      const r = simulate(cloneBoard(order), oppBoard);
      tries++;
      topK.offer(order, bgPosScore(r));
      if (bgPosScore(r) > bgPosScore(best)) {
        best = r;
        bestMine = cloneBoard(order);
      }
      yield;
    }
  } else {
    const cur = cloneBoard(indexed);
    for (let pass = 0; pass < hillPasses; pass++) {
      let improved = false;
      for (let i = 0; i < cur.length; i++) {
        for (let j = i + 1; j < cur.length; j++) {
          const next = cloneBoard(cur);
          const a = next[i]!;
          next[i] = next[j]!;
          next[j] = a;
          const r = simulate(cloneBoard(next), oppBoard);
          tries++;
          topK.offer(next, bgPosScore(r));
          if (bgPosScore(r) > bgPosScore(best)) {
            best = r;
            bestMine = cloneBoard(next);
            for (let k = 0; k < cur.length; k++) cur[k] = next[k]!;
            improved = true;
          }
          yield;
        }
      }
      if (!improved) break;
    }
  }

  return {
    mine: bestMine,
    win: best.win,
    tie: best.tie,
    loss: best.loss,
    tries,
    candidates: topK.list(),
  };
}

export function searchBestBgLineup(
  mine: readonly SimMinion[],
  opp: readonly SimMinion[],
  simulate: (mine: SimMinion[], opp: SimMinion[]) => BgPosScore,
  opts?: BgPosSearchOptions,
): BgPosSearchResult | null {
  const it = searchSteps(mine, opp, simulate, opts);
  let step = it.next();
  while (!step.done) step = it.next();
  return step.value;
}

/** 每处理这么多次模拟就让出一次事件循环（主进程 IPC 路径用，B-16） */
export const BG_POS_SEARCH_YIELD_EVERY = 8;

/** 异步驱动：与同步版结果一致，只是分片让出事件循环，不阻塞广播节流 */
export async function searchBestBgLineupAsync(
  mine: readonly SimMinion[],
  opp: readonly SimMinion[],
  simulate: (mine: SimMinion[], opp: SimMinion[]) => BgPosScore,
  opts?: BgPosSearchOptions & { yieldEvery?: number },
): Promise<BgPosSearchResult | null> {
  const every = Math.max(1, opts?.yieldEvery ?? BG_POS_SEARCH_YIELD_EVERY);
  const it = searchSteps(mine, opp, simulate, opts);
  let step = it.next();
  let n = 0;
  while (!step.done) {
    n++;
    if (n % every === 0) await new Promise<void>((resolve) => setImmediate(resolve));
    step = it.next();
  }
  return step.value;
}
