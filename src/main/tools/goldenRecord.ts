/**
 * P0-B 金标输入的**录制钩子**（只在设了 `HM_GOLDEN_RECORD` 时生效）。
 *
 * 为什么是钩子而不是「从测试里抄一份 case 表」：约 1.5 万行引擎测试用 `fixtures/powerLog.ts`
 * 的 DSL 就地拼行，`feedPower(` 有 698 处调用、`new Tracker(` 有 42 处，没有任何集中登记点。
 * 手抄意味着每条 case 抄一次、以后每加一条测试再抄一次，而且抄错了不会红。
 * 钩子反过来：**一行既有测试都不动**，用 `node --import` 把本模块预载进 `node --test` 的
 * 子进程，运行期截获每次喂进 `Tracker.feedPower` / `PowerLogParser.handleLine` 的行序列，
 * 连同当时注入的假卡表与所属测试名落盘，由 `dumpGolden` 去重后用干净的 Tracker 重放。
 *
 * 测试名的取法：在预载阶段用 `node:test` 的**根级 beforeEach/afterEach** 登记钩子，
 * 回调参数即将要跑的 TestContext（`name` / `filePath`）。根级钩子对嵌套子测试同样生效，
 * 且不受测试文件用 `import test from` 还是 `import { test } from` 的影响
 * （默认导出是 node:test 那个可调用的 exports 对象本身，改不动它的绑定）。
 *
 * 落盘格式：`<HM_GOLDEN_RECORD>/<pid>.jsonl`，每行一条 GoldenRecordRow（普通 JSON，
 * canonical 化由 dumpGolden 统一做）。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { PowerLogParser } from '../hs/powerLog';
import { Tracker } from '../tracker';

/** 一次 feedPower 的入参（catchup 标志影响解析口径，必须与行一起留存） */
export interface GoldenChunk {
  lines: string[];
  catchup: boolean;
  catchupFinal: boolean;
}

/** 卡库种子操作：重放时在干净 CardsDb 上按序重放 */
export interface GoldenCardsSeed {
  method: string;
  args: unknown[];
}

export interface GoldenRecordRow {
  /** tracker = 经 Tracker.feedPower；parser = 直接喂裸 PowerLogParser.handleLine */
  kind: 'tracker' | 'parser';
  chunks: GoldenChunk[];
  /** 本用例注入的假卡库种子；null = 空卡库；'unavailable' = 有不可序列化的注入 */
  cards: GoldenCardsSeed[] | null | 'unavailable';
  /** 来源测试，形如 `src/main/test/x.test.ts::用例名` */
  tests: string[];
}

/** 可重放的卡库种子方法（参数必须能 JSON 往返） */
const SERIALIZABLE_SEEDS = new Set([
  'loadFromArray',
  'loadRelated',
  'mergeExternal',
  'loadFirestonePack',
  'setDemoMode',
]);
/** 依赖磁盘 / 网络的卡库注入：录下即判定该用例不可重放 VM */
const OPAQUE_SEEDS = ['load', 'loadFromFiles', 'loadCacheOnly', 'refreshRelated'];

interface Pending {
  row: GoldenRecordRow;
  flushedLines: number;
}

const recordDir = process.env.HM_GOLDEN_RECORD;
if (recordDir) install(recordDir);

function install(dir: string): void {
  fs.mkdirSync(dir, { recursive: true });
  const outFile = path.join(dir, `${process.pid}.jsonl`);

  /** 当前正在跑的测试（node:test 单文件内顺序执行，一层栈足够） */
  const testStack: string[] = [];
  const pending = new Map<object, Pending>();
  /** 本次 test 内被喂过的记录（afterEach 冲刷） */
  let touched = new Set<Pending>();

  const cardsSeeds = new WeakMap<CardsDb, GoldenCardsSeed[] | 'unavailable'>();

  const noteSeed = (db: CardsDb, method: string, args: unknown[]): void => {
    const prev = cardsSeeds.get(db);
    if (prev === 'unavailable') return;
    let stored: unknown[];
    try {
      stored = JSON.parse(JSON.stringify(args)) as unknown[];
      if (stored.length !== args.length) throw new Error('arity');
    } catch {
      cardsSeeds.set(db, 'unavailable');
      return;
    }
    const list = prev ?? [];
    list.push({ method, args: stored });
    cardsSeeds.set(db, list);
  };

  for (const method of SERIALIZABLE_SEEDS) {
    patch(CardsDb.prototype as unknown as Record<string, unknown>, method, (db, args) =>
      noteSeed(db as CardsDb, method, args),
    );
  }
  for (const method of OPAQUE_SEEDS) {
    patch(CardsDb.prototype as unknown as Record<string, unknown>, method, (db) => {
      cardsSeeds.set(db as CardsDb, 'unavailable');
    });
  }

  const seedsOf = (db: CardsDb | undefined): GoldenRecordRow['cards'] => {
    if (!db) return null;
    const seeds = cardsSeeds.get(db);
    if (seeds === 'unavailable') return 'unavailable';
    if (!seeds || seeds.length === 0) {
      // 没有任何记录在案的注入，但库里有卡（例如构造前就被别处载入）：不可复现
      return (db as unknown as { count?: number }).count ? 'unavailable' : null;
    }
    return seeds;
  };

  const recordOf = (owner: object, kind: GoldenRecordRow['kind'], db?: CardsDb): Pending => {
    let entry = pending.get(owner);
    if (!entry) {
      entry = { row: { kind, chunks: [], cards: null, tests: [] }, flushedLines: -1 };
      pending.set(owner, entry);
    }
    entry.row.cards = seedsOf(db);
    const name = testStack.at(-1);
    if (name && !entry.row.tests.includes(name)) entry.row.tests.push(name);
    touched.add(entry);
    return entry;
  };

  /* ---------- Tracker.feedPower：整块行 + catchup 标志 ---------- */
  const trackerProto = Tracker.prototype as unknown as Record<string, unknown>;
  const origFeedPower = trackerProto.feedPower as (
    this: Tracker,
    lines: string[],
    catchup: boolean,
    catchupFinal?: boolean,
  ) => void;
  /** Tracker.feedPower 内部走 this.power.handleLine：期间关掉裸解析器通道，避免同一序列录两遍 */
  let insideTracker = 0;
  trackerProto.feedPower = function recordedFeedPower(
    this: Tracker,
    lines: string[],
    catchup: boolean,
    catchupFinal = true,
  ): void {
    const entry = recordOf(this, 'tracker', this.cardsDb);
    entry.row.chunks.push({ lines: [...lines], catchup: !!catchup, catchupFinal: !!catchupFinal });
    insideTracker++;
    try {
      origFeedPower.call(this, lines, catchup, catchupFinal);
    } finally {
      insideTracker--;
    }
  };

  /* ---------- 裸 PowerLogParser.handleLine：逐行累积成一个块 ---------- */
  const parserProto = PowerLogParser.prototype as unknown as Record<string, unknown>;
  const origHandleLine = parserProto.handleLine as (this: PowerLogParser, raw: string) => void;
  parserProto.handleLine = function recordedHandleLine(this: PowerLogParser, raw: string): void {
    if (!insideTracker) {
      const entry = recordOf(this, 'parser');
      const last = entry.row.chunks.at(-1);
      if (last) last.lines.push(raw);
      else entry.row.chunks.push({ lines: [raw], catchup: false, catchupFinal: true });
    }
    origHandleLine.call(this, raw);
  };

  /* ---------- node:test 根钩子：取当前用例名 ---------- */
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const nodeTest = require('node:test') as {
    beforeEach(fn: (ctx: { name?: string; filePath?: string }) => void): void;
    afterEach(fn: () => void): void;
  };
  nodeTest.beforeEach((ctx) => {
    testStack.push(`${sourceOf(ctx?.filePath)}::${ctx?.name ?? '(anonymous)'}`);
  });
  nodeTest.afterEach(() => {
    testStack.pop();
    if (testStack.length === 0) {
      const batch = touched;
      touched = new Set();
      flush(batch);
    }
  });

  process.on('exit', () => flush(new Set(pending.values())));

  function flush(batch: Set<Pending>): void {
    let text = '';
    for (const entry of batch) {
      const lineCount = entry.row.chunks.reduce((n, c) => n + c.lines.length, 0);
      if (lineCount === 0 || lineCount === entry.flushedLines) continue;
      entry.flushedLines = lineCount;
      text += `${JSON.stringify(entry.row)}\n`;
    }
    if (text) fs.appendFileSync(outFile, text);
  }
}

/** 在原型方法上挂一个「先记账再原样调用」的包装 */
function patch(
  proto: Record<string, unknown>,
  method: string,
  note: (self: unknown, args: unknown[]) => void,
): void {
  const original = proto[method];
  if (typeof original !== 'function') return;
  const fn = original as (this: unknown, ...args: unknown[]) => unknown;
  proto[method] = function patched(this: unknown, ...args: unknown[]): unknown {
    note(this, args);
    return fn.apply(this, args);
  };
}

/** `.test-dist/main/test/x.test.js` → `src/main/test/x.test.ts`（落盘的是源码路径，便于追溯） */
function sourceOf(filePath: string | undefined): string {
  if (!filePath) return '(unknown)';
  const normalized = filePath.replaceAll('\\', '/');
  const at = normalized.indexOf('/.test-dist/main/');
  if (at < 0) return normalized;
  return `src/main/${normalized.slice(at + '/.test-dist/main/'.length).replace(/\.js$/, '.ts')}`;
}
