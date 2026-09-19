/**
 * P0-B：Power 日志域的金标产出（`fixtures/golden/power/**`）。
 *
 * 输入来自两处：
 *  1. 录制钩子（`goldenRecord.ts`）在一次带 `HM_GOLDEN_RECORD` 的 `node --test` 全量跑里
 *     截获的所有行序列——覆盖面等于既有测试本身，且不动任何一条测试；
 *  2. 真实竞技场日志 `src/main/test/fixtures/arena-underground-2026-09-10/`（整份 Power.log，
 *     连同 Decks.log / Arena.log 联动）。
 *
 * 每个 case 用**干净的** Tracker + 确定性时钟重放，产出 events.jsonl / vm.json / meta.json。
 */
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { spawnSync } from 'node:child_process';
import * as zlib from 'node:zlib';
import * as os from 'node:os';
import { CardsDb, type CardData } from '../cards';
import { decodeCardsSnapshot } from '../cardsSnapshot';
import { ArenaStore } from '../arenaStore';
import { ArenaLogParser, arenaDraftModeEndsRun } from '../hs/arenaLog';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import type { PowerEvent } from '../hs/powerLog';
import { canonicalJson, canonicalJsonFile, canonicalJsonLines } from './canonicalJson';
import { GOLDEN_NOW_MS, goldenNow } from './goldenClock';
import type { GoldenCardsSeed, GoldenChunk, GoldenRecordRow } from './goldenRecord';
import { type GoldenWriter } from './goldenWriter';

/** 金标固定 locale：既有测试一律 `defaultSettings('zh-CN')` + zhCN 卡库快照 */
const GOLDEN_LOCALE = 'zh-CN';
const GOLDEN_SNAPSHOT_LOCALE = 'zhCN';

/**
 * 单个合成 case 的输入行上限。唯一越线的是 logWatcher 的「8 MiB 日志追赶分块让出」
 * 性能用例（6.5 万行重复噪声行），它验的是主线程阻塞时长而非解析语义，留进金标只会
 * 让仓库多背十几 MB。越线的 case 整条跳过并在统计里报数。
 */
const MAX_CASE_LINES = 20_000;

export interface PowerCaseStat {
  cases: number;
  realCases: number;
  events: number;
  vmSkipped: number;
  duplicatesMerged: number;
  oversizeSkipped: number;
}

interface UniqueCase {
  hash: string;
  row: GoldenRecordRow;
  tests: string[];
}

/* ------------------------------------------------------------------ 录制 */

/**
 * 以 `HM_GOLDEN_RECORD` 跑一遍全量 `node --test`，把每条喂进 Tracker / PowerLogParser 的
 * 行序列落盘。必须用 `.test-dist` 里的钩子：测试文件 require 的是同一棵产物树，
 * 只有同一份模块实例才能被打上补丁。
 */
export function recordPowerInputs(opts: {
  repoRoot: string;
  recordDir: string;
  testFiles: string[];
}): void {
  fs.rmSync(opts.recordDir, { recursive: true, force: true });
  fs.mkdirSync(opts.recordDir, { recursive: true });
  const hook = path.join(opts.repoRoot, '.test-dist/main/tools/goldenRecord.js');
  if (!fs.existsSync(hook)) {
    throw new Error(`录制钩子缺失：${hook}（先跑 npm run build:test）`);
  }
  const result = spawnSync(
    process.execPath,
    [
      '--import',
      new URL(`file://${hook}`).href,
      '--test',
      '--test-timeout=60000',
      '--test-reporter=dot',
      '--test-reporter-destination=stdout',
      ...opts.testFiles,
    ],
    {
      cwd: opts.repoRoot,
      stdio: ['ignore', 'inherit', 'inherit'],
      env: { ...process.env, HM_GOLDEN_RECORD: opts.recordDir },
    },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      `录制跑的 node --test 退出码 ${result.status}：既有测试必须全绿才能导出金标（金标是它们的固化）`,
    );
  }
}

/** 读回所有录制文件并按输入内容去重（同一序列多次出现只留一份，来源测试名全记） */
function collectUniqueCases(recordDir: string): { cases: UniqueCase[]; merged: number } {
  const byHash = new Map<string, UniqueCase>();
  let total = 0;
  const files = fs.existsSync(recordDir) ? fs.readdirSync(recordDir).sort() : [];
  for (const name of files) {
    if (!name.endsWith('.jsonl')) continue;
    const text = fs.readFileSync(path.join(recordDir, name), 'utf8');
    for (const line of text.split('\n')) {
      if (!line.trim()) continue;
      const row = JSON.parse(line) as GoldenRecordRow;
      if (!row.chunks?.length) continue;
      total++;
      // 去重口径：输入行序列 + catchup 标志 + 注入的假卡表。三者任一不同 → 不同 case，
      // 因为同一串行配不同卡库会走出不同的 VM（卡名 / 费用 / 职业全从卡库来）。
      const hash = sha256(canonicalJson({ chunks: row.chunks, cards: row.cards }));
      const found = byHash.get(hash);
      if (found) {
        for (const t of row.tests) if (!found.tests.includes(t)) found.tests.push(t);
        continue;
      }
      byHash.set(hash, { hash, row, tests: [...row.tests] });
    }
  }
  const cases = [...byHash.values()];
  for (const c of cases) c.tests.sort();
  // 稳定排序：先按来源测试（可读），同源再按 hash
  cases.sort(
    (a, b) => (a.tests[0] ?? '').localeCompare(b.tests[0] ?? '', 'en') || cmp(a.hash, b.hash),
  );
  return { cases, merged: total - cases.length };
}

/* ------------------------------------------------------------------ 重放 */

export interface ReplayResult {
  events: PowerEvent[];
  vm: Record<string, unknown> | null;
}

/**
 * 干净 Tracker + 固定时钟重放一段行序列。
 *
 * `decksLines` 是可选的 Decks.log 行（真实对局 case 才有，见 `dumpRealGame`）：
 * 它在 Power.log 之前喂进去，卡组才会绑上，`vm.deck` 与依赖「牌在不在卡组码里」的
 * 计数器（myNotInDeck 等）才与导出时一致。缺了它重放出来的是另一份 VM。
 */
export function replayPower(
  chunks: readonly GoldenChunk[],
  db: CardsDb,
  decksLines?: readonly string[],
): ReplayResult {
  const tracker = new Tracker(db, () => defaultSettings(GOLDEN_LOCALE));
  tracker.now = goldenNow;
  if (decksLines?.length) tracker.feedDecks([...decksLines]);
  const events: PowerEvent[] = [];
  const inner = tracker.power.onEvent;
  tracker.power.onEvent = (ev) => {
    events.push(ev);
    inner.call(tracker.power, ev);
  };
  try {
    for (const chunk of chunks) {
      tracker.feedPower(chunk.lines, chunk.catchup, chunk.catchupFinal);
    }
    return { events, vm: vmSnapshot(tracker) };
  } finally {
    tracker.dispose();
  }
}

/** 规格 §2.3 的 VM 快照键集合 */
function vmSnapshot(tracker: Tracker): Record<string, unknown> {
  return {
    game: tracker.gameVM(),
    deck: tracker.deckVM(),
    opp: tracker.oppVM(),
    secrets: tracker.secretVM(),
    grave: tracker.graveVM(),
    board: tracker.boardVM(),
    counters: tracker.countersVM(),
    effects: tracker.effectsVM(),
    discover: tracker.discoverVM(),
    bg: tracker.bgVM(),
    bgPool: tracker.bgPoolVM(),
  };
}

/* ------------------------------------------------------------------ 卡库 */

export interface SnapshotInfo {
  locale: string;
  build: number;
  generatedAt: string;
  cardCount: number;
}

/** 读随包 zhCN 快照（不联网）；返回卡表与 build 号供 meta.json 记账 */
export function loadBundledSnapshot(
  repoRoot: string,
  locale = GOLDEN_SNAPSHOT_LOCALE,
): { cards: CardData[]; info: SnapshotInfo } {
  const file = path.join(repoRoot, 'data', `cards-snapshot-${locale}.json.gz`);
  const text = zlib.gunzipSync(fs.readFileSync(file)).toString('utf8');
  const snapshot = decodeCardsSnapshot(text);
  if (!snapshot) throw new Error(`随包卡库快照不可用：${file}`);
  return {
    cards: snapshot.cards,
    info: {
      locale: snapshot.locale,
      build: snapshot.build,
      generatedAt: snapshot.generatedAt,
      cardCount: snapshot.cards.length,
    },
  };
}

/** 假卡表：把录制到的种子操作按序重放到一个干净 CardsDb 上 */
export function dbFromSeeds(repoRoot: string, seeds: readonly GoldenCardsSeed[]): CardsDb {
  const db = new CardsDb(path.join(repoRoot, '.golden-cache'), {
    bundledDir: path.join(repoRoot, 'data'),
  });
  for (const seed of seeds) {
    const fn = (db as unknown as Record<string, unknown>)[seed.method];
    if (typeof fn !== 'function') throw new Error(`未知卡库种子方法 ${seed.method}`);
    (fn as (...a: unknown[]) => unknown).apply(db, seed.args);
  }
  return db;
}

/* ------------------------------------------------------------------ 落盘 */

export function dumpPower(opts: {
  repoRoot: string;
  recordDir: string;
  writer: GoldenWriter;
  snapshotCards: CardData[];
  snapshotInfo: SnapshotInfo;
}): PowerCaseStat {
  const { cases, merged } = collectUniqueCases(opts.recordDir);
  const stat: PowerCaseStat = {
    cases: 0,
    realCases: 0,
    events: 0,
    vmSkipped: 0,
    duplicatesMerged: merged,
    oversizeSkipped: 0,
  };
  // 空卡库 / 快照卡库各建一次复用：CardsDb.index 要建搜索索引，2 万张卡不能每 case 建一遍
  const snapshotDb = new CardsDb(path.join(opts.repoRoot, '.golden-cache'), {
    bundledDir: path.join(opts.repoRoot, 'data'),
  });
  snapshotDb.loadFromArray(opts.snapshotCards);

  // 真实日志由 dumpRealGame 单独成 case：录制里 arenaRealGame.test 喂的是同一份行，
  // 内容相同则跳过，避免 1.4 MB 的日志在金标里躺两份。
  const realLines = realPowerLines(opts.repoRoot);
  const realHash = sha256(realLines.join('\n'));

  const used = new Set<string>();
  for (const item of cases) {
    const lineCount = item.row.chunks.reduce((n, c) => n + c.lines.length, 0);
    if (lineCount > MAX_CASE_LINES) {
      stat.oversizeSkipped++;
      continue;
    }
    if (sha256(item.row.chunks.flatMap((c) => c.lines).join('\n')) === realHash) continue;
    const name = caseName(item, used);
    const dir = `power/${name}`;
    const cardsMode = item.row.cards;

    let db: CardsDb;
    let cardsDb: string;
    if (cardsMode === 'unavailable') {
      // 注入不可序列化（读盘 / 联网的卡库）：只导出 events，不导出 vm（口径见 README）
      db = snapshotDb;
      cardsDb = 'unavailable';
    } else if (cardsMode && cardsMode.length) {
      db = dbFromSeeds(opts.repoRoot, cardsMode);
      cardsDb = 'fake';
    } else {
      db = snapshotDb;
      cardsDb = 'snapshot';
    }

    const replayed = replayPower(item.row.chunks, db);
    stat.events += replayed.events.length;
    stat.cases++;

    opts.writer.writeCompressible(`${dir}/input.log`, logText(item.row.chunks));
    opts.writer.writeCompressible(`${dir}/events.jsonl`, canonicalJsonLines(replayed.events));
    const emitVm = cardsDb !== 'unavailable';
    if (emitVm) opts.writer.writeText(`${dir}/vm.json`, canonicalJsonFile(replayed.vm));
    else stat.vmSkipped++;
    if (cardsDb === 'fake') {
      opts.writer.writeText(`${dir}/cards.json`, canonicalJsonFile(cardsMode));
    }
    opts.writer.writeText(
      `${dir}/meta.json`,
      canonicalJsonFile({
        source: 'synthetic',
        kind: item.row.kind,
        testFile: sourceFileOf(item.tests[0]),
        testName: testNameOf(item.tests[0]),
        testNames: item.tests,
        locale: GOLDEN_LOCALE,
        cardsSnapshot: cardsDb === 'snapshot' ? GOLDEN_SNAPSHOT_LOCALE : null,
        cardsSnapshotBuild: cardsDb === 'snapshot' ? opts.snapshotInfo.build : null,
        cardsDb,
        chunks: item.row.chunks.map((c) => ({
          lines: c.lines.length,
          catchup: c.catchup,
          catchupFinal: c.catchupFinal,
        })),
        lineCount,
        inputSha256: item.hash,
        nowMs: GOLDEN_NOW_MS,
        hasVm: emitVm,
      }),
    );
  }

  dumpRealGame(opts, stat, snapshotDb);
  return stat;
}

/**
 * 真实竞技场日志：整份 Power.log 作为单个 case，并喂 Decks.log（卡组绑定）与
 * Arena.log（轮次表），因此 vm 里能看到 Decks / Arena 联动的结果。
 */
function dumpRealGame(
  opts: {
    repoRoot: string;
    writer: GoldenWriter;
    snapshotInfo: SnapshotInfo;
  },
  stat: PowerCaseStat,
  snapshotDb: CardsDb,
): void {
  const src = path.join(opts.repoRoot, 'src/main/test/fixtures/arena-underground-2026-09-10');
  const dir = 'power/real-arena-underground-2026-09-10';
  const powerRaw = fs.readFileSync(path.join(src, 'Power.log'), 'utf8');
  const decksRaw = fs.readFileSync(path.join(src, 'Decks.log'), 'utf8');
  const arenaRaw = fs.readFileSync(path.join(src, 'Arena.log'), 'utf8');
  // LogWatcher 的口径：按 \n 切、丢空行、剥掉行尾 \r
  const split = (t: string): string[] =>
    t
      .split('\n')
      .filter((l) => l.length > 0)
      .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l));

  const tracker = new Tracker(snapshotDb, () => defaultSettings(GOLDEN_LOCALE));
  tracker.now = goldenNow;
  const events: PowerEvent[] = [];
  const inner = tracker.power.onEvent;
  tracker.power.onEvent = (ev) => {
    events.push(ev);
    inner.call(tracker.power, ev);
  };
  const matches: unknown[] = [];
  tracker.onMatch = (m) => {
    matches.push(m);
  };
  const arenaDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-golden-arena-'));
  const arena = new ArenaStore(path.join(arenaDir, 'arena.json'), {
    persistDebounceMs: 0,
    now: goldenNow,
  });
  try {
    tracker.feedDecks(split(decksRaw));
    feedArenaLog(arena, split(arenaRaw));
    tracker.feedPower(split(powerRaw), false);
    // 与合成 case 同一格式契约：input.log 恒为 CRLF 连接的行序列 + 末尾 CRLF
    const powerChunk: GoldenChunk = {
      lines: split(powerRaw),
      catchup: false,
      catchupFinal: true,
    };
    opts.writer.writeCompressible(`${dir}/input.log`, logText([powerChunk]));
    opts.writer.writeText(`${dir}/decks.log`, `${split(decksRaw).join('\r\n')}\r\n`);
    opts.writer.writeText(`${dir}/arena.log`, `${split(arenaRaw).join('\r\n')}\r\n`);
    opts.writer.writeCompressible(`${dir}/events.jsonl`, canonicalJsonLines(events));
    opts.writer.writeText(`${dir}/vm.json`, canonicalJsonFile(vmSnapshot(tracker)));
    opts.writer.writeText(`${dir}/matches.json`, canonicalJsonFile(matches));
    opts.writer.writeText(
      `${dir}/arena-runs.json`,
      canonicalJsonFile(normalizeArenaRunIds(arena.list(), arena.list())),
    );
    opts.writer.writeText(
      `${dir}/meta.json`,
      canonicalJsonFile({
        source: 'real',
        kind: 'tracker',
        testFile: 'src/main/test/arenaRealGame.test.ts',
        testName: '真实竞技场对局（2026-09-10 地下竞技场，整份 Power.log）',
        testNames: ['src/main/test/arenaRealGame.test.ts'],
        locale: GOLDEN_LOCALE,
        cardsSnapshot: GOLDEN_SNAPSHOT_LOCALE,
        cardsSnapshotBuild: opts.snapshotInfo.build,
        cardsDb: 'snapshot',
        chunks: [{ lines: powerChunk.lines.length, catchup: false, catchupFinal: true }],
        lineCount: powerChunk.lines.length,
        // 与合成 case 同一口径：sha256(canonical({ chunks, cards }))
        inputSha256: sha256(canonicalJson({ chunks: [powerChunk], cards: null })),
        nowMs: GOLDEN_NOW_MS,
        hasVm: true,
        feedsDecksLog: true,
        feedsArenaLog: true,
        // 该 case 的输入不止 Power.log：重放器要按这张表把另外两份日志也喂进去
        // （顺序即此处 feed 的顺序：Decks → Arena → Power）。合成 case 只有
        // input.log，不写这个键。
        inputs: ['decks.log', 'arena.log', 'input.log'],
      }),
    );
    stat.events += events.length;
    stat.cases++;
    stat.realCases++;
  } finally {
    tracker.dispose();
    arena.dispose();
    fs.rmSync(arenaDir, { recursive: true, force: true });
  }
}

/**
 * Arena.log 行 → ArenaStore（口径抄 mainBoot/bootArena.ts 的事件接线，也是
 * arenaRealGame.test 的 feedArenaLive 的同一份）。
 *
 * 两处刻意的确定性处理：
 *  - `reset()` 不传会话目录：传了就会去 stat(Arena.log).mtimeMs 当锚点，而 mtime 随每次
 *    clone / checkout 变，金标会跟着变；
 *  - 逐行喂 `catchup=false`（实时口径），锚点因此是注入的 GOLDEN_NOW_MS。
 */
export function feedArenaLog(store: ArenaStore, lines: readonly string[]): void {
  const parser = new ArenaLogParser(goldenNow);
  parser.reset();
  parser.onEvent = (ev) => {
    if (ev.type === 'begin') store.beginRun(ev.runKey, ev.ts);
    else if (ev.type === 'redraftBegin') store.beginRedraft(ev.ts);
    else if (ev.type === 'hero') store.setHero(ev.heroCardId, ev.snapshot, ev.ts);
    else if (ev.type === 'pick') store.addPick(ev.cardId, ev.name, ev.ts);
    else if (ev.type === 'containsBegin') store.beginContains(ev.runKey, ev.relatedRunKey, ev.ts);
    else if (ev.type === 'contains') store.addContains(ev.cardId);
    else if (ev.type === 'mode') {
      store.setDraftMode(ev.mode);
      if (arenaDraftModeEndsRun(ev.mode)) store.markDone(ev.mode);
    }
  };
  for (const line of lines) parser.handleLine(line, false);
  store.finishContains();
}

/**
 * 轮次 id 归一。
 *
 * `arenaStore.newId()` 是 `Date.now().toString(36) + Math.random()...`：每次跑都不同，
 * 而且它只是本地存档的主键，Rust 侧会生成自己的一套，逐字节对拍这个字段毫无意义。
 * 因此按时间序把每个 id 换成 `run-<序号>`，**递归替换整棵 JSON 里出现的同一串**
 * （任何交叉引用字段跟着一起换），其余字段原样保留。
 */
export function normalizeArenaRunIds<T>(value: T, runs: readonly { id: string }[]): T {
  const map = new Map<string, string>();
  runs.forEach((run, i) => {
    if (run.id && !map.has(run.id)) map.set(run.id, `run-${i}`);
  });
  const walk = (node: unknown): unknown => {
    if (typeof node === 'string') return map.get(node) ?? node;
    if (Array.isArray(node)) return node.map(walk);
    if (node && typeof node === 'object') {
      const out: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(node as Record<string, unknown>)) out[k] = walk(v);
      return out;
    }
    return node;
  };
  return walk(value) as T;
}

/** 真实日志的行（按 LogWatcher 口径切分），用于识别录制里同一份日志的重复 case */
function realPowerLines(repoRoot: string): string[] {
  const file = path.join(repoRoot, 'src/main/test/fixtures/arena-underground-2026-09-10/Power.log');
  return fs
    .readFileSync(file, 'utf8')
    .split('\n')
    .filter((l) => l.length > 0)
    .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l));
}

/* ------------------------------------------------------------------ 杂项 */

function logText(chunks: readonly GoldenChunk[]): string {
  // 规格：保留 CRLF（真实 Power.log 的磁盘形态）
  const lines = chunks.flatMap((c) => c.lines);
  return lines.length ? `${lines.join('\r\n')}\r\n` : '';
}

function caseName(item: UniqueCase, used: Set<string>): string {
  const file = sourceFileOf(item.tests[0]);
  const stem =
    path
      .basename(file)
      .replace(/\.test\.ts$/, '')
      .replace(/[^A-Za-z0-9_-]/g, '') || 'case';
  let name = `${stem}-${item.hash.slice(0, 12)}`;
  // 极低概率的 12 位前缀碰撞：退到全长
  if (used.has(name)) name = `${stem}-${item.hash}`;
  used.add(name);
  return name;
}

function sourceFileOf(testId: string | undefined): string {
  return (testId ?? '(unknown)::').split('::')[0] || '(unknown)';
}

function testNameOf(testId: string | undefined): string {
  const at = (testId ?? '').indexOf('::');
  return at < 0 ? '(unknown)' : (testId ?? '').slice(at + 2);
}

function sha256(text: string): string {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

function cmp(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}
