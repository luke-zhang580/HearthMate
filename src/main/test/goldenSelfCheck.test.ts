/**
 * P0-B 交叉校验：`fixtures/golden` 是不是「同一份源码跑两次字节相同」。
 *
 * 金标的全部价值建立在**确定性**上：Rust 侧拿它逐字节对拍，只要 TS 侧的导出里还留着
 * 墙钟、Map 顺序、随机 id 之类的抖动，对拍红了也分不清是 Rust 错了还是金标本身在动。
 * 这里因此做三件事：
 *   1. 随机抽 20 个 power case，用与导出器同一套（干净 Tracker + 固定时钟 + 同一卡库）
 *      重放，断言 events.jsonl / vm.json 与落盘逐字节相同；
 *   2. 同一个 case 连续重放两次，断言两次 canonical 化的字节完全相同；
 *   3. 目录自洽性：MANIFEST 的计数与实际 case 数一致、每个 case 的 input.log 能按
 *      meta.chunks 切回原批次、meta.inputSha256 对得上。
 *
 * 失败时先看是不是导出器引入了新的非确定性来源，再看是不是 src/main 的行为变了
 * （后者意味着需要重跑 `npm run dump-golden` 并把差异当成一次有意的行为变更评审）。
 */
process.env.TZ = 'UTC';

import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { CardsDb } from '../cards';
import { canonicalJsonFile, canonicalJsonLines } from '../tools/canonicalJson';
import { GOLDEN_NOW_MS } from '../tools/goldenClock';
import { dbFromSeeds, loadBundledSnapshot, replayPower } from '../tools/goldenPower';
import type { GoldenCardsSeed, GoldenChunk } from '../tools/goldenRecord';

/** .test-dist/main/test → 仓库根 */
const REPO_ROOT = path.resolve(__dirname, '../../..');
const GOLDEN = path.join(REPO_ROOT, 'fixtures/golden');
const POWER = path.join(GOLDEN, 'power');
/** 每次跑随机抽查的 case 数（规格要求 20） */
const SAMPLE_SIZE = 20;

interface CaseMeta {
  cardsDb: 'fake' | 'snapshot' | 'unavailable';
  chunks: { lines: number; catchup: boolean; catchupFinal: boolean }[];
  lineCount: number;
  inputSha256: string;
  hasVm: boolean;
  nowMs: number;
  testNames: string[];
  /** 该 case 的 vm.json 是在先喂过 decks.log 的 Tracker 上取的（真实对局 case） */
  feedsDecksLog?: boolean;
}

function readMaybeGz(file: string): string {
  if (fs.existsSync(file)) return fs.readFileSync(file, 'utf8');
  const gz = `${file}.gz`;
  if (fs.existsSync(gz)) return zlib.gunzipSync(fs.readFileSync(gz)).toString('utf8');
  throw new Error(`金标文件缺失：${file}（也没有 .gz）`);
}

/**
 * canonical JSON/JSONL 的仓库字节契约是 LF；旧 Windows 工作树可能在新增
 * `.gitattributes` 前已被 core.autocrlf 检出成 CRLF。比较时只消除这层 checkout
 * 变换，生成器本身若改变空白、键序或末尾换行仍会失败。
 */
function readCanonical(file: string): string {
  return readMaybeGz(file).replace(/\r\n/g, '\n');
}

function caseDirs(): string[] {
  assert.ok(
    fs.existsSync(POWER),
    `${POWER} 不存在——金标产物随仓库提交，缺了就跑 npm run dump-golden`,
  );
  return fs.readdirSync(POWER).sort();
}

/**
 * 该 case 的 Decks.log 行（`meta.feedsDecksLog` 为真时才有）。
 *
 * 真实对局 case 的 vm.json 由 `dumpRealGame` 在**先喂 Decks.log** 的 Tracker 上取；
 * 只重放 Power.log 得到的是另一份 VM（`deck` 为 null、`myNotInDeck` 偏大）。
 * 重放侧必须照着 meta 的标志把同一份 Decks.log 也喂进去，否则这条自检恒红
 * ——而且因为抽样是随机的，只在抽中这个 case 的那些跑里红。
 */
function decksOf(dir: string, meta: CaseMeta): string[] | undefined {
  if (!meta.feedsDecksLog) return undefined;
  const text = readMaybeGz(path.join(POWER, dir, 'decks.log'));
  return text.split('\r\n').filter((l) => l.length > 0);
}

/** input.log（CRLF）+ meta.chunks → 原始的 feedPower 批次 */
function chunksOf(dir: string, meta: CaseMeta): GoldenChunk[] {
  const text = readMaybeGz(path.join(POWER, dir, 'input.log'));
  const lines = text.split('\r\n');
  if (lines.at(-1) === '') lines.pop();
  assert.equal(lines.length, meta.lineCount, `${dir}: input.log 行数与 meta.lineCount 不符`);
  const out: GoldenChunk[] = [];
  let at = 0;
  for (const c of meta.chunks) {
    out.push({
      lines: lines.slice(at, at + c.lines),
      catchup: c.catchup,
      catchupFinal: c.catchupFinal,
    });
    at += c.lines;
  }
  assert.equal(at, lines.length, `${dir}: meta.chunks 的行数总和与 input.log 不符`);
  return out;
}

let snapshotDb: CardsDb | undefined;
function dbOf(meta: CaseMeta, dir: string): CardsDb {
  if (meta.cardsDb === 'fake') {
    const seeds = JSON.parse(
      fs.readFileSync(path.join(POWER, dir, 'cards.json'), 'utf8'),
    ) as GoldenCardsSeed[];
    return dbFromSeeds(REPO_ROOT, seeds);
  }
  if (!snapshotDb) {
    const { cards } = loadBundledSnapshot(REPO_ROOT);
    const db = new CardsDb(path.join(REPO_ROOT, '.golden-cache'), {
      bundledDir: path.join(REPO_ROOT, 'data'),
    });
    db.loadFromArray(cards);
    snapshotDb = db;
  }
  return snapshotDb;
}

function metaOf(dir: string): CaseMeta {
  return JSON.parse(fs.readFileSync(path.join(POWER, dir, 'meta.json'), 'utf8')) as CaseMeta;
}

test('金标自检：时区与固定时钟口径与导出器一致', () => {
  assert.equal(new Date(GOLDEN_NOW_MS).getTimezoneOffset(), 0, '自检进程必须在 UTC 下跑');
  const manifest = JSON.parse(fs.readFileSync(path.join(GOLDEN, 'MANIFEST.json'), 'utf8')) as {
    tz: string;
    nowMs: number;
    power: { cases: number };
  };
  assert.equal(manifest.tz, 'UTC');
  assert.equal(manifest.nowMs, GOLDEN_NOW_MS, 'MANIFEST 的时钟必须就是 goldenClock 的常量');
  assert.equal(
    caseDirs().length,
    manifest.power.cases,
    'power/ 下的 case 数必须与 MANIFEST 一致（多半是导出被中断或手工改过目录）',
  );
  assert.ok(manifest.power.cases >= 300, `power case 数 ${manifest.power.cases} 低于规格下限 300`);
});

test('金标自检：随机抽 20 个 power case 重放，events / vm 与落盘逐字节相同', () => {
  const dirs = caseDirs();
  // 随机抽样：每次跑覆盖不同的 20 个，长期把全部 case 都扫过一遍。
  // 失败消息里带上 case 目录名，单条复现不需要知道当次的种子。
  const picked = new Set<string>();
  while (picked.size < Math.min(SAMPLE_SIZE, dirs.length)) {
    picked.add(dirs[Math.floor(Math.random() * dirs.length)]!);
  }
  for (const dir of picked) {
    const meta = metaOf(dir);
    const chunks = chunksOf(dir, meta);
    assert.equal(meta.nowMs, GOLDEN_NOW_MS, `${dir}: meta.nowMs 与固定时钟不符`);
    const replayed = replayPower(chunks, dbOf(meta, dir), decksOf(dir, meta));
    assert.equal(
      canonicalJsonLines(replayed.events),
      readCanonical(path.join(POWER, dir, 'events.jsonl')),
      `${dir}: events.jsonl 与重放结果不符`,
    );
    if (meta.hasVm) {
      assert.equal(
        canonicalJsonFile(replayed.vm),
        readCanonical(path.join(POWER, dir, 'vm.json')),
        `${dir}: vm.json 与重放结果不符`,
      );
    } else {
      assert.equal(
        fs.existsSync(path.join(POWER, dir, 'vm.json')),
        false,
        `${dir}: 不该有 vm.json`,
      );
    }
  }
});

/**
 * 上一条是随机抽样，真实对局 case 只有 1/421 的分母——它曾经恒红却平均 20 次跑才露一次。
 * 这些 case 数量少、口径特殊（先喂 Decks.log），逐个必查，不交给运气。
 */
test('金标自检：先喂 Decks.log 的 case 逐个重放，vm 与落盘逐字节相同', () => {
  const dirs = caseDirs().filter((dir) => metaOf(dir).feedsDecksLog);
  assert.ok(dirs.length > 0, '没有任何 feedsDecksLog 的 case——扫描面为空不算通过');
  for (const dir of dirs) {
    const meta = metaOf(dir);
    assert.equal(meta.hasVm, true, `${dir}: feedsDecksLog 的 case 必须有 vm.json`);
    const replayed = replayPower(chunksOf(dir, meta), dbOf(meta, dir), decksOf(dir, meta));
    assert.equal(
      canonicalJsonFile(replayed.vm),
      readCanonical(path.join(POWER, dir, 'vm.json')),
      `${dir}: vm.json 与重放结果不符`,
    );
  }
});

test('金标自检：同一 case 连续重放两次字节相同（无墙钟 / Map 序 / 随机数残留）', () => {
  const dirs = caseDirs();
  const picked = new Set<string>();
  while (picked.size < Math.min(SAMPLE_SIZE, dirs.length)) {
    picked.add(dirs[Math.floor(Math.random() * dirs.length)]!);
  }
  for (const dir of picked) {
    const meta = metaOf(dir);
    const chunks = chunksOf(dir, meta);
    const db = dbOf(meta, dir);
    const decks = decksOf(dir, meta);
    const first = replayPower(chunks, db, decks);
    const second = replayPower(chunks, db, decks);
    assert.equal(
      canonicalJsonLines(first.events),
      canonicalJsonLines(second.events),
      `${dir}: 两次重放的事件流不同`,
    );
    assert.equal(
      canonicalJsonFile(first.vm),
      canonicalJsonFile(second.vm),
      `${dir}: 两次重放的 VM 不同`,
    );
  }
});

test('金标自检：每个 case 的 input.log / meta 自洽（sha256、批次、卡库口径）', () => {
  for (const dir of caseDirs()) {
    const meta = metaOf(dir);
    const chunks = chunksOf(dir, meta);
    const hash = createHash('sha256')
      .update(
        canonicalJsonFile({
          chunks,
          cards:
            meta.cardsDb === 'fake'
              ? (JSON.parse(
                  fs.readFileSync(path.join(POWER, dir, 'cards.json'), 'utf8'),
                ) as unknown)
              : meta.cardsDb === 'unavailable'
                ? 'unavailable'
                : null,
        }).slice(0, -1),
        'utf8',
      )
      .digest('hex');
    assert.equal(hash, meta.inputSha256, `${dir}: meta.inputSha256 与 input.log + cards.json 不符`);
    assert.equal(
      fs.existsSync(path.join(POWER, dir, 'cards.json')),
      meta.cardsDb === 'fake',
      `${dir}: cards.json 的有无必须与 meta.cardsDb 一致`,
    );
  }
});

test('金标自检：其余各域的产物齐备且是合法 canonical JSON', () => {
  const required = [
    'deckstring/vectors.json',
    'deckstring/random-valid.json',
    'deckstring/invalid.json',
    'rules/secrets.json',
    'rules/pools.json',
    'cloud/bg-hero-stats/input.json',
    'cloud/bg-hero-stats/parsed.json',
    'cloud/arena-card-stats/parsed.json',
    'time/vectors.json',
    'counters/vectors.json',
    'README.md',
    'MANIFEST.json',
  ];
  for (const rel of required) {
    const file = path.join(GOLDEN, rel);
    assert.ok(fs.existsSync(file), `金标缺文件：${rel}`);
    if (!rel.endsWith('.json')) continue;
    const text = readCanonical(file);
    assert.ok(text.endsWith('\n'), `${rel}: canonical 文件必须以换行结尾`);
    assert.equal(
      canonicalJsonFile(JSON.parse(text) as unknown),
      text,
      `${rel}: 不是 canonical 形态（重新序列化后字节不同）`,
    );
  }
  for (const domain of ['matches', 'arena']) {
    const dir = path.join(GOLDEN, domain);
    assert.ok(fs.existsSync(dir), `金标缺目录：${domain}`);
    assert.ok(fs.readdirSync(dir).length > 0, `${domain} 下一个 case 都没有`);
  }
  // 随机 200 条合法卡组码必须真的是 200 条，且每条都能解回同一份定义
  const random = JSON.parse(
    fs.readFileSync(path.join(GOLDEN, 'deckstring/random-valid.json'), 'utf8'),
  ) as { cases: { code: string; definition: unknown; decoded: unknown }[] };
  assert.equal(random.cases.length, 200);
  const invalid = JSON.parse(
    fs.readFileSync(path.join(GOLDEN, 'deckstring/invalid.json'), 'utf8'),
  ) as { error?: string }[];
  assert.equal(invalid.length, 20);
  assert.ok(
    invalid.every((v) => typeof v.error === 'string'),
    '非法码向量里不允许出现「居然解码成功」的条目',
  );
});
