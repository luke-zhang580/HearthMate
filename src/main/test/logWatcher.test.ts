import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  CATCHUP_FAIL_BUDGET_MS,
  CATCHUP_MAX_FAILURES,
  findLineStart,
  lineExceedsBytes,
  LogWatcher,
  logIngestErrorText,
  mergePowerLoadingLines,
  interleaveDecksIntoBatches,
  deckLineDueAt,
  splitCatchupLogLines,
  wholeCatchupStart,
  MAX_WHOLE_CATCHUP_BYTES,
} from '../hs/logWatcher';
import { LoadingScreenParser } from '../hs/loadingScreen';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import type { MatchRecord } from '../types';
import { MatchStore } from '../stats';

const CREATE_GAME = 'GameState.DebugPrintPower() - CREATE_GAME';
const P = (s: string) => `D 10:00:00.0000000 ${s}`;
const POWER = (s: string) => P(`GameState.DebugPrintPower() - ${s}`);
const GAME = (s: string) => P(`GameState.DebugPrintGame() - ${s}`);
const AT = (time: string, s: string) => `D ${time} ${s}`;
const POWER_AT = (time: string, s: string) => AT(time, `GameState.DebugPrintPower() - ${s}`);
const LOADING = (prev: string, curr: string) =>
  P(`LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${curr}`);
const LOADING_AT = (time: string, prev: string, curr: string) =>
  AT(time, `LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${curr}`);

interface Captured {
  lines: string[];
  catchup: boolean;
}

/** 建一个 <hsDir>/Logs/Hearthstone_.../ 会话目录 */
function makeSession(): { hsDir: string; sess: string } {
  const hsDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-lw-'));
  const sess = path.join(hsDir, 'Logs', 'Hearthstone_2026_08_13_10_00_00');
  fs.mkdirSync(sess, { recursive: true });
  return { hsDir, sess };
}

/**
 * 触发一次内部轮询并等待本轮分块追赶收口（tick / catchupIdle 走私有与测试接口）。
 * L1 之后追赶按 setImmediate 逐块推进，同步 tick 只负责启动。
 */
async function tick(w: LogWatcher): Promise<void> {
  (w as unknown as { tick(): void }).tick();
  await w.catchupIdle();
}

async function startCapturing(
  hsDir: string,
): Promise<{ w: LogWatcher; power: Captured[]; decks: Captured[] }> {
  const w = new LogWatcher(() => hsDir);
  const power: Captured[] = [];
  const decks: Captured[] = [];
  w.on('power-lines', (lines: string[], catchup: boolean) => power.push({ lines, catchup }));
  w.on('decks-lines', (lines: string[], catchup: boolean) => decks.push({ lines, catchup }));
  w.start(); // 首次 tick 启动 initSession + 分块追赶
  w.stop(); // 后续轮询改为测试里手动 tick，保证确定性
  await w.catchupIdle(); // 分块追赶按 setImmediate 推进，等它收口
  return { w, power, decks };
}

test('L1 initSession: 追赶从窗口内最早一局 CREATE_GAME 起，跨多个分块流式发出', async () => {
  const { hsDir, sess } = makeSession();
  // 更早的一局：应用启动前已打完，L1 之前会被永久丢弃
  const oldLine = P('GameState.DebugPrintPower() - TAG_CHANGE Entity=old filler') + '\r\n';
  const before = P(CREATE_GAME) + '\r\n' + oldLine.repeat(1200); // ≈110KB 旧内容
  // 最后一局：CREATE_GAME 之后再写 >128KB（约 1600 行），迫使扫描跨越多个 64KB 分块
  const afterCount = 1600;
  const afterLine =
    P('GameState.DebugPrintPower() - TAG_CHANGE Entity=cur tag=TURN value=1') + '\r\n';
  const power = before + P(CREATE_GAME) + '\r\n' + afterLine.repeat(afterCount);
  fs.writeFileSync(path.join(sess, 'Power.log'), power);

  const { power: got } = await startCapturing(hsDir);
  const lines = got.flatMap((batch) => batch.lines);
  assert.ok(got.length > 1, '超过分块上限的追赶应流式分批发出');
  assert.ok(got.every((batch) => batch.catchup));
  assert.equal(lines.length, 2 + 1200 + afterCount, '两局的 CREATE_GAME 行 + 全部内容');
  assert.ok(lines[0].includes(CREATE_GAME));
  assert.equal(
    lines.filter((l) => l.includes(CREATE_GAME)).length,
    2,
    '同会话更早的对局也必须补记，而不是只重放最后一局',
  );
});

/** 把 watcher 事件接到一个 Tracker 上，收集落库的战绩记录（L1 补记 / 幂等用） */
function wireTracker(hsDir: string): {
  watcher: LogWatcher;
  records: MatchRecord[];
  tracker: Tracker;
} {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  const records: MatchRecord[] = [];
  tracker.onMatch = (match) => records.push(match);
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('session', (dir: string) => tracker.resetSession(dir));
  watcher.on('loading-lines', (lines: string[]) => tracker.feedLoading(lines));
  watcher.on('power-lines', (lines: string[], catchup: boolean, final?: boolean) =>
    tracker.feedPower(lines, catchup, final ?? true),
  );
  watcher.on('power-catchup-end', () => tracker.finishPowerCatchup());
  return { watcher, records, tracker };
}

/** 一整局：CREATE_GAME 头 + 双方玩家定义 + 结算，时刻决定 matchSourceKey */
function syntheticGame(time: string, winner: 1 | 2): string[] {
  return [
    POWER_AT(time, 'CREATE_GAME'),
    POWER_AT(time, '    GameEntity EntityID=1'),
    POWER_AT(time, '        tag=CARDTYPE value=GAME'),
    POWER_AT(time, '    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    POWER_AT(time, '        tag=CONTROLLER value=1'),
    POWER_AT(time, '        tag=CARDTYPE value=PLAYER'),
    POWER_AT(time, '    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    POWER_AT(time, '        tag=CONTROLLER value=2'),
    POWER_AT(time, '        tag=CARDTYPE value=PLAYER'),
    AT(time, 'GameState.DebugPrintGame() - GameType=GT_RANKED'),
    AT(time, 'GameState.DebugPrintGame() - PlayerID=1, PlayerName=Me#123'),
    AT(time, 'GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    POWER_AT(time, 'TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    POWER_AT(time, `TAG_CHANGE Entity=${winner === 1 ? 3 : 2} tag=PLAYSTATE value=LOST`),
    POWER_AT(time, `TAG_CHANGE Entity=${winner === 1 ? 2 : 3} tag=PLAYSTATE value=WON`),
    POWER_AT(time, 'TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('L1 initSession: 启动前已打完的多局全部补记，重复追赶按 sourceKey 幂等', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const games = [
    ...syntheticGame('10:00:00.0000000', 1),
    ...syntheticGame('10:20:00.0000000', 2),
    ...syntheticGame('10:40:00.0000000', 1),
  ];
  fs.writeFileSync(powerFile, games.join('\r\n') + '\r\n');

  const first = wireTracker(hsDir);
  first.watcher.start();
  first.watcher.stop();
  await first.watcher.catchupIdle();
  assert.equal(first.records.length, 3, '同会话三局都应补记，而不是只记最后一局');
  assert.deepEqual(
    first.records.map((r) => r.result),
    ['WON', 'LOST', 'WON'],
    '补记顺序与日志顺序一致',
  );
  const keys = first.records.map((r) => r.sourceKey);
  assert.equal(new Set(keys).size, 3, '每局的 sourceKey 必须互不相同');
  assert.ok(
    keys.every((k) => typeof k === 'string' && k.length > 0),
    '补记的战绩必须带稳定 sourceKey，否则落库侧无法去重',
  );

  // 第二次冷启动（同一份日志）：sourceKey 必须逐字节一致，落库侧据此幂等
  const second = wireTracker(hsDir);
  second.watcher.start();
  second.watcher.stop();
  await second.watcher.catchupIdle();
  assert.deepEqual(
    second.records.map((r) => r.sourceKey),
    keys,
    '重复追赶必须产生同一组 sourceKey',
  );
  assert.deepEqual(
    second.records.map((r) => r.ts),
    first.records.map((r) => r.ts),
    '重复追赶的对局时刻也必须稳定',
  );
  const store = new MatchStore(path.join(hsDir, 'matches.json'));
  for (const record of [...first.records, ...second.records]) store.appendUnique(record);
  assert.equal(store.list().length, 3, '两轮补记合计只落库三条');
});

test('L1 initSession: 8 MiB 日志追赶分块让出，主线程单次阻塞 < 50 ms', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const chunk: string[] = [POWER('CREATE_GAME'), POWER('    GameEntity EntityID=1')];
  // 真实形状的热路径行（TAG_CHANGE），凑够 8 MiB
  const line = POWER(
    'TAG_CHANGE Entity=[entityName=Filler id=42 zone=PLAY player=1] tag=ATK value=3',
  );
  const perLine = Buffer.byteLength(line, 'utf8') + 2;
  const count = Math.ceil((8 * 1024 * 1024) / perLine);
  for (let i = 0; i < count; i++) chunk.push(line);
  fs.writeFileSync(powerFile, chunk.join('\r\n') + '\r\n');
  assert.ok(fs.statSync(powerFile).size >= 8 * 1024 * 1024, '夹具必须 ≥ 8 MiB');

  const { watcher } = wireTracker(hsDir);
  const gaps: number[] = [];
  let last = performance.now();
  const probe = setInterval(() => {
    const now = performance.now();
    gaps.push(now - last);
    last = now;
  }, 2);
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
  } finally {
    clearInterval(probe);
  }
  assert.ok(gaps.length > 20, `探针必须在追赶期间反复运行（实际 ${gaps.length} 次）`);
  const worst = gaps.reduce((a, b) => Math.max(a, b), 0);
  const total = gaps.reduce((a, b) => a + b, 0);
  // 同步追赶会把整段时间变成一个空档（worst ≈ total）；分块让出后每块只占几毫秒。
  assert.ok(
    worst < total / 3,
    `最大阻塞不得占整段追赶的三分之一以上（${worst.toFixed(1)}/${total.toFixed(1)}ms）`,
  );
  // 目标线 50ms。四核机并行跑测试时探针本身会被 OS 挤走，只在本段没被明显拖慢时校验绝对值。
  if (total < 1000) {
    assert.ok(worst < 50, `追赶期主线程单次阻塞必须 < 50ms（实际 ${worst.toFixed(1)}ms）`);
  }
});

test('L1 catchupProgress: 追赶期给出 phase/bytesDone/bytesTotal，收口后清空', async () => {
  const { hsDir, sess } = makeSession();
  const lines = [POWER('CREATE_GAME')];
  for (let i = 0; i < 40_000; i++) lines.push(POWER(`TAG_CHANGE Entity=${i} tag=ATK value=1`));
  fs.writeFileSync(path.join(sess, 'Power.log'), lines.join('\r\n') + '\r\n');

  const watcher = new LogWatcher(() => hsDir);
  const seen: string[] = [];
  watcher.on('status', () => {
    const progress = watcher.catchupProgress;
    if (progress) seen.push(progress.phase);
  });
  assert.equal(watcher.catchupProgress, undefined, '空闲时无进度');
  watcher.start();
  watcher.stop();
  const midway = watcher.catchupProgress ?? {
    phase: 'scan' as const,
    bytesDone: -1,
    bytesTotal: -1,
  };
  assert.ok(midway.bytesTotal > 0, '追赶在途时必须能读到进度');
  assert.ok(midway.bytesDone <= midway.bytesTotal);
  await watcher.catchupIdle();
  assert.equal(watcher.catchupProgress, undefined, '收口后进度清空');
  assert.ok(seen.includes('scan') || seen.includes('replay'), '进度必须经 status 透出');
});

test('initSession: 分块 Power catchup 完整结束前不因 HUB 场景提前清理', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'LoadingScreen.log'), LOADING('GAMEPLAY', 'HUB') + '\r\n');
  const header = [
    POWER('CREATE_GAME'),
    POWER('    GameEntity EntityID=1'),
    POWER('        tag=CARDTYPE value=GAME'),
    POWER('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    POWER('        tag=CONTROLLER value=1'),
    POWER('        tag=CARDTYPE value=PLAYER'),
    POWER('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    POWER('        tag=CONTROLLER value=2'),
    POWER('        tag=CARDTYPE value=PLAYER'),
    GAME('GameType=GT_RANKED'),
    GAME('PlayerID=1, PlayerName=Me#123'),
    GAME('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
  ];
  const filler = Array.from({ length: 1800 }, (_, i) =>
    POWER(`TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=${i % 10}`),
  );
  const ending = [
    POWER('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST'),
    POWER('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON'),
    POWER('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
  fs.writeFileSync(
    path.join(sess, 'Power.log'),
    [...header, ...filler, ...ending].join('\r\n') + '\r\n',
  );

  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (match) => recorded.push(match);
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('session', (dir: string) => tracker.resetSession(dir));
  watcher.on('loading-lines', (lines: string[]) => tracker.feedLoading(lines));
  watcher.on('power-lines', (lines: string[], catchup: boolean, final?: boolean) =>
    tracker.feedPower(lines, catchup, final ?? true),
  );
  watcher.on('power-catchup-end', () => tracker.finishPowerCatchup());
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();
  assert.equal(recorded.length, 1);
  assert.equal(tracker.gameVM().inGame, false);
});

test('initSession: 追赶停在行边界，未完成行由增量阶段完整拼出（不丢行）', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  // 文件尾部是半截行（模拟追赶瞬间炉石正写到一半）
  fs.writeFileSync(
    powerFile,
    P(CREATE_GAME) +
      '\r\n' +
      P('TAG_CHANGE Entity=a tag=T value=1') +
      '\r\n' +
      'D 10:00:02.0000000 TAG_CHANGE Ent',
  );

  const { w, power: got } = await startCapturing(hsDir);
  assert.equal(got.length, 1);
  assert.deepEqual(
    got[0].lines.map((l) => l.includes('CREATE_GAME') || l.includes('value=1')),
    [true, true],
    '追赶只发完整行，半截行不发',
  );

  // 炉石补完这行并继续写：增量读取应拼出完整行，一字节不丢
  fs.appendFileSync(
    powerFile,
    'ity=b tag=T value=2\r\n' + P('TAG_CHANGE Entity=c tag=T value=3') + '\r\n',
  );
  await tick(w);
  assert.equal(got.length, 2);
  assert.equal(got[1].catchup, false);
  assert.deepEqual(got[1].lines, [
    'D 10:00:02.0000000 TAG_CHANGE Entity=b tag=T value=2',
    P('TAG_CHANGE Entity=c tag=T value=3'),
  ]);
});

test('findLineStart: marker 位于扫描下界内但日志前缀跨界时回看完整行首', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-line-start-'));
  const file = path.join(dir, 'Power.log');
  const line = P(CREATE_GAME);
  const content = `old line\n${line}\n`;
  fs.writeFileSync(file, content);
  const lineStart = Buffer.byteLength('old line\n');
  const markerPos = content.indexOf(CREATE_GAME);
  const fd = fs.openSync(file, 'r');
  try {
    assert.equal(findLineStart(fd, markerPos, lineStart + 12), lineStart);
  } finally {
    fs.closeSync(fd);
  }
});

test('findLineStart: 超出额外回看窗口时返回未知而非伪造行首', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-line-start-long-'));
  const file = path.join(dir, 'Power.log');
  const prefix = 'x'.repeat(70 * 1024);
  const content = `${prefix}${CREATE_GAME}\n`;
  fs.writeFileSync(file, content);
  const fd = fs.openSync(file, 'r');
  try {
    assert.equal(findLineStart(fd, prefix.length, prefix.length), null);
  } finally {
    fs.closeSync(fd);
  }
});

test('initSession: Power catchup 瞬时 EIO 后重试，历史内容不降级为实时流', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  const mutableFs = fsDefault as unknown as { readSync: typeof fs.readSync };
  const originalRead = mutableFs.readSync;
  let fail = true;
  mutableFs.readSync = ((...args: Parameters<typeof fs.readSync>) => {
    if (fail) {
      fail = false;
      const error = new Error('transient read failure') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (originalRead as (...values: Parameters<typeof fs.readSync>) => number)(...args);
  }) as typeof fs.readSync;
  const watcher = new LogWatcher(() => hsDir);
  const got: Captured[] = [];
  watcher.on('power-lines', (lines: string[], catchup: boolean) => got.push({ lines, catchup }));
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
    assert.equal(got.length, 0);
  } finally {
    mutableFs.readSync = originalRead;
  }
  await tick(watcher);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, true);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('initSession: Loading catchup 瞬时 EIO 后整批仍按 catchup 重试', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  fs.writeFileSync(path.join(sess, 'LoadingScreen.log'), `${LOADING('GAMEPLAY', 'HUB')}\r\n`);
  const mutableFs = fsDefault as unknown as { readSync: typeof fs.readSync };
  const originalRead = mutableFs.readSync;
  let fail = true;
  mutableFs.readSync = ((...args: Parameters<typeof fs.readSync>) => {
    if (fail) {
      fail = false;
      const error = new Error('transient loading read failure') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (originalRead as (...values: Parameters<typeof fs.readSync>) => number)(...args);
  }) as typeof fs.readSync;
  const watcher = new LogWatcher(() => hsDir);
  const got: { kind: string; catchup: boolean }[] = [];
  watcher.on('loading-lines', (_lines: string[], catchup: boolean) =>
    got.push({ kind: 'loading', catchup }),
  );
  watcher.on('power-lines', (_lines: string[], catchup: boolean) =>
    got.push({ kind: 'power', catchup }),
  );
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
    assert.equal(got.length, 0);
  } finally {
    mutableFs.readSync = originalRead;
  }
  await tick(watcher);
  assert.deepEqual(got, [
    { kind: 'loading', catchup: true },
    { kind: 'power', catchup: true },
  ]);
});

test('initSession: 没有 CREATE_GAME 时不追赶，仅从记录大小起增量', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, P('LoadingScreen noise without game') + '\r\n');

  const { w, power: got } = await startCapturing(hsDir);
  assert.equal(got.length, 0, '无 CREATE_GAME 不应有追赶事件');

  fs.appendFileSync(powerFile, P(CREATE_GAME) + '\r\n');
  await tick(w);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, false);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('initSession: 无 CREATE_GAME 但含实体快照（崩溃重连）→ 从 GameEntity 锚点追赶', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  // 重连续写的日志：没有 CREATE_GAME，直接是对局中的实体快照段
  const snapshot =
    [
      P('GameState.DebugPrintPower() -     GameEntity EntityID=1'),
      P('GameState.DebugPrintPower() -         tag=TURN value=7'),
      P('GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=CS2_029'),
      P('GameState.DebugPrintPower() -     tag=ZONE value=HAND'),
    ].join('\r\n') + '\r\n';
  fs.writeFileSync(powerFile, snapshot);

  const { w, power: got } = await startCapturing(hsDir);
  assert.equal(got.length, 1, '快照存量应整档追赶');
  assert.equal(got[0].catchup, true);
  assert.equal(got[0].lines.length, 5);
  assert.ok(got[0].lines[0].includes('GameEntity EntityID=1'));

  // 追赶后进入增量：后续写入照常读到
  fs.appendFileSync(
    powerFile,
    P('GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=8') + '\r\n',
  );
  await tick(w);
  assert.equal(got.length, 2);
  assert.equal(got[1].catchup, false);
});

test('initSession: 稀疏大快照固定上限流式读取，尾部半行留给 Tail', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const sparseSize = 32 * 1024 * 1024;
  const anchor = sparseSize - 4096;
  const complete =
    [POWER('    GameEntity EntityID=1'), POWER('        tag=TURN value=7')].join('\r\n') + '\r\n';
  const partial = POWER('TAG_CHANGE Entity=1 tag=TURN value=');
  const initial = Buffer.from(complete, 'utf8');
  const tail = Buffer.from(partial, 'utf8');

  const fd = fs.openSync(powerFile, 'w');
  try {
    fs.ftruncateSync(fd, sparseSize);
    fs.writeSync(fd, initial, 0, initial.length, 0);
    fs.writeSync(fd, Buffer.from('\n'), 0, 1, anchor - 1);
    fs.writeSync(fd, tail, 0, tail.length, anchor);
    fs.ftruncateSync(fd, anchor + tail.length);
  } finally {
    fs.closeSync(fd);
  }

  const mutableFs = fsDefault as unknown as { readSync: typeof fs.readSync };
  const originalReadSync = mutableFs.readSync;
  const invokeReadSync = originalReadSync as unknown as (...args: unknown[]) => number;
  let maxRequested = 0;
  mutableFs.readSync = ((...args: unknown[]) => {
    if (typeof args[3] === 'number') maxRequested = Math.max(maxRequested, args[3]);
    return invokeReadSync(...args);
  }) as typeof fs.readSync;

  let capture: Awaited<ReturnType<typeof startCapturing>>;
  try {
    capture = await startCapturing(hsDir);
  } finally {
    mutableFs.readSync = originalReadSync;
  }

  const catchupLines = capture.power.flatMap((batch) => batch.lines);
  assert.equal(maxRequested <= 64 * 1024, true, `单次读取不得超过 64KiB（实际 ${maxRequested}）`);
  assert.equal(catchupLines.length, 2, '尾部半行不应在追赶阶段发出');
  assert.ok(catchupLines[0].includes('GameEntity EntityID=1'));

  fs.appendFileSync(powerFile, '8\r\n');
  await tick(capture.w);
  const liveLines = capture.power.filter((batch) => !batch.catchup).flatMap((batch) => batch.lines);
  assert.deepEqual(liveLines, [POWER('TAG_CHANGE Entity=1 tag=TURN value=8')]);
});

test('initSession: CREATE_GAME 之前的观战标记先单独回放（观战会话中途启动）', async () => {
  const { hsDir, sess } = makeSession();
  const spectate = 'D 10:00:00.0000000 ==== Begin Spectating 1st player ====';
  fs.writeFileSync(
    path.join(sess, 'Power.log'),
    spectate +
      '\r\n' +
      P(CREATE_GAME) +
      '\r\n' +
      P('GameState.DebugPrintPower() - TAG_CHANGE Entity=x tag=TURN value=1') +
      '\r\n',
  );

  const { power: got } = await startCapturing(hsDir);
  assert.equal(got.length, 2, '标记行单独一批 + CREATE_GAME 尾部一批');
  assert.equal(got[0].catchup, true);
  assert.deepEqual(got[0].lines, [spectate], '观战标记先于对局行回放');
  assert.ok(got[1].lines[0].includes(CREATE_GAME));

  // 已退出观战（End 在 Begin 之后）则不回放标记
  const { hsDir: hsDir2, sess: sess2 } = makeSession();
  fs.writeFileSync(
    path.join(sess2, 'Power.log'),
    spectate +
      '\r\n' +
      'D 10:00:01.0000000 ==== End Spectator Mode ====' +
      '\r\n' +
      P(CREATE_GAME) +
      '\r\n',
  );
  const { power: got2 } = await startCapturing(hsDir2);
  assert.equal(got2.length, 1, '已退出观战不回放标记');
  assert.ok(got2[0].lines[0].includes(CREATE_GAME));
});

test('initSession: 观战 Begin 距最新 CREATE_GAME 超过 8MiB 仍保守识别', async () => {
  const { hsDir, sess } = makeSession();
  const file = path.join(sess, 'Power.log');
  const begin = Buffer.from('D 10:00:00.0000000 ==== Begin Spectating 1st player ====\r\n');
  const create = Buffer.from(P(CREATE_GAME) + '\r\n');
  const anchor = 9 * 1024 * 1024;
  const fd = fs.openSync(file, 'w');
  try {
    fs.writeSync(fd, begin, 0, begin.length, 0);
    fs.writeSync(fd, Buffer.from('\n'), 0, 1, anchor - 1);
    fs.writeSync(fd, create, 0, create.length, anchor);
    fs.ftruncateSync(fd, anchor + create.length);
  } finally {
    fs.closeSync(fd);
  }
  const { power } = await startCapturing(hsDir);
  assert.ok(power[0]?.lines[0]?.includes('Begin Spectating'));
  assert.ok(power.flatMap((batch) => batch.lines).some((line) => line.includes(CREATE_GAME)));
});

test('wholeCatchupStart / splitCatchupLogLines：整读上限与 NUL/超长行过滤', async () => {
  assert.equal(wholeCatchupStart(100), 0);
  assert.equal(wholeCatchupStart(MAX_WHOLE_CATCHUP_BYTES), 0);
  assert.equal(wholeCatchupStart(MAX_WHOLE_CATCHUP_BYTES + 10), 10);
  assert.equal(wholeCatchupStart(0), 0);
  assert.deepEqual(splitCatchupLogLines('a\r\nb\n\nc'), ['a', 'b', 'c']);
  assert.deepEqual(splitCatchupLogLines('ok\nbad\0line\nnext'), ['ok', 'next']);
  assert.deepEqual(splitCatchupLogLines(`ok\n${'x'.repeat(1024 * 1024 + 1)}\nnext`), [
    'ok',
    'next',
  ]);
});

test('initSession: Decks 追赶丢弃 NUL 行且保留后续增量', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(
    path.join(sess, 'Decks.log'),
    P('Finding Game With Deck...') + '\r\n' + 'bad\0deck-line\r\n' + P('### 我的卡组') + '\r\n',
  );
  const { decks } = await startCapturing(hsDir);
  const lines = decks.flatMap((batch) => batch.lines);
  assert.equal(lines.length, 2);
  assert.ok(lines.every((line) => !line.includes('\0')));
  assert.ok(lines[0].includes('Finding Game'));
  assert.ok(lines[1].includes('我的卡组'));
});

test('initSession: 其余日志整档追赶；缺失文件容错并可后续增量', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(
    path.join(sess, 'Decks.log'),
    P('Finding Game With Deck...') + '\r\n' + P('### 我的卡组') + '\r\n',
  );
  // Power.log / Arena.log / LoadingScreen.log 都不存在

  const { w, power, decks } = await startCapturing(hsDir);
  assert.equal(decks.length, 1);
  assert.equal(decks[0].catchup, true);
  assert.equal(decks[0].lines.length, 2);
  assert.equal(power.length, 0);

  // 之后炉石才创建 Power.log：增量轮询应从头读到
  fs.writeFileSync(path.join(sess, 'Power.log'), P(CREATE_GAME) + '\r\n');
  await tick(w);
  assert.equal(power.length, 1);
  assert.equal(power[0].catchup, false);
  assert.ok(power[0].lines[0].includes(CREATE_GAME));
});

test('initSession: Decks 与 Power catchup 按时间交错，结束后的编辑不提前绑定', async () => {
  const { hsDir, sess } = makeSession();
  const decksFile = path.join(sess, 'Decks.log');
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(
    decksFile,
    ['D 09:59:00.0000000 Decks - deck=A', 'D 10:30:00.0000000 Decks - deck=B'].join('\r\n') +
      '\r\n',
  );
  fs.writeFileSync(
    powerFile,
    [
      'D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME',
      'D 10:20:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
    ].join('\r\n') + '\r\n',
  );
  // 锚点必须晚于 fixture 最后一行；否则测试在本地凌晨跨过“未来 6 小时”阈值时会映射到不同日期。
  const anchor = new Date(2026, 7, 14, 12, 0, 0);
  fs.utimesSync(decksFile, anchor, anchor);
  fs.utimesSync(powerFile, anchor, anchor);
  const order: string[] = [];
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('decks-lines', (lines: string[]) => {
    for (const line of lines) order.push(line.includes('deck=A') ? 'deck-A' : 'deck-B');
  });
  watcher.on('power-lines', (lines: string[]) => {
    for (const line of lines) order.push(line.includes('CREATE_GAME') ? 'create' : 'complete');
  });
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();
  assert.deepEqual(order, ['deck-A', 'create', 'complete', 'deck-B']);
});

test('deckLineDueAt：无时间事件不提前带时间的 Decks；同时刻 Decks 在前', async () => {
  assert.equal(deckLineDueAt(null, null), true);
  assert.equal(deckLineDueAt(10, null), false);
  assert.equal(deckLineDueAt(null, 10), true);
  assert.equal(deckLineDueAt(10, 10), true);
  assert.equal(deckLineDueAt(9, 10), true);
  assert.equal(deckLineDueAt(11, 10), false);
});

test('interleaveDecksIntoBatches：与 catchup 同口径，局前卡组在 CREATE 前、局后编辑在 COMPLETE 后', async () => {
  const anchor = new Date(2026, 7, 14, 12, 0, 0).getTime();
  const power = [
    'D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME',
    'D 10:20:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
  ];
  const decks = ['D 09:59:00.0000000 Decks - deck=A', 'D 10:30:00.0000000 Decks - deck=B'];
  const merged = interleaveDecksIntoBatches(
    [{ kind: 'power-lines', lines: power }],
    decks,
    anchor,
    anchor,
    anchor,
  );
  assert.deepEqual(
    merged.map((batch) => batch.kind),
    ['decks-lines', 'power-lines', 'decks-lines'],
  );
  assert.ok(merged[0].lines[0].includes('deck=A'));
  assert.equal(merged[1].lines.length, 2);
  assert.ok(merged[2].lines[0].includes('deck=B'));
});

test('tick: 实时增量 Decks 与 Power 按时间交错，不整批 Decks 先发', async () => {
  const { hsDir, sess } = makeSession();
  const decksFile = path.join(sess, 'Decks.log');
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(decksFile, '');
  fs.writeFileSync(powerFile, '');
  const { w } = await startCapturing(hsDir);
  const order: string[] = [];
  w.on('decks-lines', (lines: string[]) => {
    for (const line of lines) order.push(line.includes('deck=A') ? 'deck-A' : 'deck-B');
  });
  w.on('power-lines', (lines: string[]) => {
    for (const line of lines) order.push(line.includes('CREATE_GAME') ? 'create' : 'complete');
  });
  fs.writeFileSync(
    decksFile,
    ['D 09:59:00.0000000 Decks - deck=A', 'D 10:30:00.0000000 Decks - deck=B'].join('\r\n') +
      '\r\n',
  );
  fs.writeFileSync(
    powerFile,
    [
      'D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME',
      'D 10:20:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
    ].join('\r\n') + '\r\n',
  );
  const anchor = new Date(2026, 7, 14, 12, 0, 0);
  fs.utimesSync(decksFile, anchor, anchor);
  fs.utimesSync(powerFile, anchor, anchor);
  await tick(w);
  assert.deepEqual(order, ['deck-A', 'create', 'complete', 'deck-B']);
});

test('initSession: Decks 前缀无时间行继承后续时间而不提前到当前对局前', async () => {
  const { hsDir, sess } = makeSession();
  const decksFile = path.join(sess, 'Decks.log');
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(
    decksFile,
    ['Decks continuation without timestamp', 'D 11:00:00.0000000 Decks - deck=B'].join('\r\n') +
      '\r\n',
  );
  fs.writeFileSync(powerFile, 'D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\r\n');
  const anchor = new Date(2026, 7, 14, 12, 0, 0);
  fs.utimesSync(decksFile, anchor, anchor);
  fs.utimesSync(powerFile, anchor, anchor);
  const order: string[] = [];
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('decks-lines', () => order.push('decks'));
  watcher.on('power-lines', () => order.push('power'));
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();
  assert.deepEqual(order, ['power', 'decks']);
});

test('mergePowerLoadingLines: 无标准时间戳的续行继承文件邻近时间', async () => {
  const power = [
    POWER_AT('10:00:00.0000000', 'TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON'),
    'D 9:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
  ];
  const loading = [LOADING_AT('10:00:01.0000000', 'GAMEPLAY', 'HUB')];
  const merged = mergePowerLoadingLines(power, loading);
  assert.deepEqual(
    merged.map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
  assert.equal(merged[0].lines.length, 2);
});

test('mergePowerLoadingLines: 整批 Power 无时间戳时 COMPLETE 仍先于离场', async () => {
  const power = [
    'GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON',
    'GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
  ];
  const loading = [LOADING_AT('10:00:01.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 同日超过 12 小时的积压不误判跨午夜', async () => {
  const power = [POWER_AT('08:00:00.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('21:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 同日凌晨 COMPLETE 到晚间离场不误判跨午夜', async () => {
  const power = [POWER_AT('05:00:00.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('23:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 同日凌晨 CREATE 到晚间离场不靠事件优先级猜跨午夜', async () => {
  const power = [POWER_AT('05:00:00.0000000', 'CREATE_GAME')];
  const loading = [LOADING_AT('23:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 深夜到凌晨仍按跨午夜排序', async () => {
  const power = [POWER_AT('23:59:59.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('00:00:01.0000000', 'GAMEPLAY', 'HUB')];
  const anchor = new Date(2026, 7, 14, 0, 0, 2).getTime();
  assert.deepEqual(
    mergePowerLoadingLines(power, loading, anchor, anchor).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 部分无时间 COMPLETE 不被稍后 Power 时间回填到离场之后', async () => {
  const power = [
    'GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
    POWER_AT('10:00:04.0000000', 'CREATE_GAME'),
  ];
  const loading = [LOADING_AT('10:00:02.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines', 'power-lines'],
  );
});

test('mergePowerLoadingLines: 从前行继承时间的无时间 CREATE 保持同文件顺序', async () => {
  const power = [
    POWER_AT('10:00:00.0000000', 'TAG_CHANGE Entity=1 tag=TURN value=1'),
    'GameState.DebugPrintPower() - CREATE_GAME',
  ];
  const loading = [LOADING_AT('10:01:00.0000000', 'GAMEPLAY', 'HUB')];
  const merged = mergePowerLoadingLines(power, loading);
  assert.deepEqual(
    merged.map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
  assert.equal(merged[0].lines.length, 2);
});

test('mergePowerLoadingLines: 十五万行不会因参数展开栈溢出', async () => {
  const power = Array.from({ length: 75_000 }, (_, i) =>
    POWER_AT(
      `10:00:${String(i % 60).padStart(2, '0')}.0000000`,
      'TAG_CHANGE Entity=1 tag=TURN value=1',
    ),
  );
  const loading = Array.from({ length: 75_000 }, (_, i) =>
    LOADING_AT(`10:01:${String(i % 60).padStart(2, '0')}.0000000`, 'HUB', 'GAMEPLAY'),
  );
  const merged = mergePowerLoadingLines(power, loading);
  assert.equal(
    merged.reduce((sum, batch) => sum + batch.lines.length, 0),
    150_000,
  );
});

test('incremental: 非离场 Loading 保持原顺序，GAMEPLAY 离场让 Power COMPLETE 先处理', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const loadingFile = path.join(sess, 'LoadingScreen.log');
  fs.writeFileSync(powerFile, '');
  fs.writeFileSync(loadingFile, '');

  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (match) => recorded.push(match);
  const order: string[] = [];
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('session', () => tracker.resetSession());
  watcher.on('loading-lines', (lines: string[]) => {
    order.push('loading');
    tracker.feedLoading(lines);
  });
  watcher.on('power-lines', (lines: string[], catchup: boolean) => {
    order.push('power');
    tracker.feedPower(lines, catchup);
  });
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();

  fs.appendFileSync(loadingFile, LOADING('HUB', 'GAMEPLAY') + '\r\n');
  fs.appendFileSync(
    powerFile,
    [
      POWER('CREATE_GAME'),
      POWER('    GameEntity EntityID=1'),
      POWER('        tag=CARDTYPE value=GAME'),
      POWER('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      POWER('        tag=CONTROLLER value=1'),
      POWER('        tag=CARDTYPE value=PLAYER'),
      POWER('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      POWER('        tag=CONTROLLER value=2'),
      POWER('        tag=CARDTYPE value=PLAYER'),
      GAME('GameType=GT_RANKED'),
      GAME('PlayerID=1, PlayerName=Me#123'),
      GAME('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      POWER('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ].join('\r\n') + '\r\n',
  );
  await tick(watcher);
  assert.deepEqual(order, ['loading', 'power'], '非破坏性 Loading 仍保持原有优先顺序');
  assert.equal(tracker.gameVM().inGame, true);

  order.length = 0;
  fs.appendFileSync(
    powerFile,
    [
      POWER('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST'),
      POWER('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON'),
      POWER('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ].join('\r\n') + '\r\n',
  );
  fs.appendFileSync(loadingFile, LOADING('GAMEPLAY', 'HUB') + '\r\n');
  await tick(watcher);

  assert.deepEqual(order, ['power', 'loading'], '同轮离场必须晚于 Power COMPLETE');
  assert.equal(recorded.length, 1, 'COMPLETE 应在 tracker 清理前完成战绩结算');
});

test('incremental: 同一 poll 跨局时按时间交错，旧离场不清掉新 CREATE_GAME', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const loadingFile = path.join(sess, 'LoadingScreen.log');
  fs.writeFileSync(powerFile, '');
  fs.writeFileSync(loadingFile, '');
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  const order: string[] = [];
  const watcher = new LogWatcher(() => hsDir);
  watcher.on('session', () => tracker.resetSession());
  watcher.on('loading-lines', (lines: string[]) => {
    order.push('loading');
    tracker.feedLoading(lines);
  });
  watcher.on('power-lines', (lines: string[], catchup: boolean) => {
    order.push('power');
    tracker.feedPower(lines, catchup);
  });
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();

  fs.appendFileSync(
    powerFile,
    [
      POWER('CREATE_GAME'),
      POWER('    GameEntity EntityID=1'),
      POWER('        tag=CARDTYPE value=GAME'),
      POWER('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      POWER('        tag=CONTROLLER value=1'),
      POWER('        tag=CARDTYPE value=PLAYER'),
      POWER('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      POWER('        tag=CONTROLLER value=2'),
      POWER('        tag=CARDTYPE value=PLAYER'),
      GAME('GameType=GT_RANKED'),
      GAME('PlayerID=1, PlayerName=Me#123'),
      GAME('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    ].join('\r\n') + '\r\n',
  );
  fs.appendFileSync(loadingFile, LOADING('HUB', 'GAMEPLAY') + '\r\n');
  await tick(watcher);
  assert.equal(tracker.gameVM().inGame, true);

  order.length = 0;
  fs.appendFileSync(
    powerFile,
    [
      POWER_AT('10:00:01.0000000', 'TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST'),
      POWER_AT('10:00:01.1000000', 'TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON'),
      POWER_AT('10:00:01.2000000', 'TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
      POWER_AT('10:00:04.0000000', 'CREATE_GAME'),
    ].join('\r\n') + '\r\n',
  );
  fs.appendFileSync(
    loadingFile,
    [
      LOADING_AT('10:00:02.0000000', 'GAMEPLAY', 'HUB'),
      LOADING_AT('10:00:03.0000000', 'HUB', 'GAMEPLAY'),
    ].join('\r\n') + '\r\n',
  );
  await tick(watcher);

  assert.deepEqual(order, ['power', 'loading', 'power']);
  assert.equal(tracker.scene, 'GAMEPLAY');
  assert.equal(tracker.gameVM().inGame, true, '旧局离场后发生的新局开始不得被回头清空');
});

test('Tail: 实时无换行超长行有界丢弃，后续完整行仍可恢复', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, '');
  const watcher = new LogWatcher(() => hsDir);
  const got: Captured[] = [];
  watcher.on('power-lines', (lines: string[], catchup: boolean) => got.push({ lines, catchup }));
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();

  fs.appendFileSync(powerFile, 'x'.repeat(2 * 1024 * 1024));
  await tick(watcher);
  const tail = (
    watcher as unknown as {
      tails: { remainder: Buffer; droppingOversizedLine: boolean }[];
    }
  ).tails[0];
  assert.ok(tail.remainder.length <= 1024 * 1024);
  assert.equal(tail.droppingOversizedLine, true);
  assert.equal(got.length, 0);

  fs.appendFileSync(powerFile, `\n${P(CREATE_GAME)}\n`);
  await tick(watcher);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, false);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('tick: hsPath 消失或切到无会话根时解除旧 session/tails 并发 status', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Power.log'), '');
  let activeHsDir = hsDir;
  const watcher = new LogWatcher(() => activeHsDir);
  let sessions = 0;
  let statuses = 0;
  let detached = 0;
  watcher.on('session', () => sessions++);
  watcher.on('status', () => statuses++);
  watcher.on('session-detached', () => detached++);
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();
  assert.equal(sessions, 1);
  assert.equal(watcher.logsDir, sess);

  const beforeMissing = statuses;
  const beforeDetached = detached;
  activeHsDir = '';
  await tick(watcher);
  assert.equal(watcher.logsDir, undefined);
  assert.equal(statuses, beforeMissing + 1, '路径消失应发一次 status');
  assert.equal(detached, beforeDetached + 1, '路径消失应发一次 session-detached');
  await tick(watcher);
  assert.equal(statuses, beforeMissing + 1, '持续缺失不应重复发 status');
  assert.equal(detached, beforeDetached + 1, '持续缺失不应重复发 session-detached');

  activeHsDir = hsDir;
  await tick(watcher);
  assert.equal(sessions, 2, '恢复同一路径也必须重新初始化，而非复用旧 tails');

  const emptyHsDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-lw-empty-'));
  fs.mkdirSync(path.join(emptyHsDir, 'Logs'));
  const beforeEmptyRoot = statuses;
  const beforeEmptyDetached = detached;
  activeHsDir = emptyHsDir;
  await tick(watcher);
  assert.equal(watcher.logsDir, undefined);
  assert.equal(statuses, beforeEmptyRoot + 1, '切到无会话日志根应发 status');
  assert.equal(detached, beforeEmptyDetached + 1, '切到无会话日志根应发 session-detached');
});

test('latestSessionDir: 旧会话静止 + 新目录出现 → 缓存期内及时切换且首行不丢', async () => {
  let now = 1_000_000;
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Power.log'), P(CREATE_GAME) + '\r\n');
  const w = new LogWatcher(
    () => hsDir,
    undefined,
    () => now,
  );
  const power: Captured[] = [];
  const sessions: string[] = [];
  w.on('power-lines', (lines: string[], catchup: boolean) => power.push({ lines, catchup }));
  w.on('session', (dir: string) => sessions.push(dir));
  w.start();
  w.stop();
  await w.catchupIdle();
  assert.equal(w.logsDir, sess);
  assert.equal(sessions[0], sess);

  const sess2 = path.join(hsDir, 'Logs', 'Hearthstone_2026_08_13_10_00_01');
  fs.mkdirSync(sess2);
  const firstLine = POWER('TAG_CHANGE Entity=newSession tag=TURN value=1');
  fs.writeFileSync(path.join(sess2, 'Power.log'), P(CREATE_GAME) + '\r\n' + firstLine + '\r\n');

  now += 200;
  await tick(w);
  now += 200;
  await tick(w);
  now += 200;
  await tick(w);

  assert.equal(w.logsDir, sess2, '缓存 4s 内也应切到新会话');
  assert.ok(sessions.includes(sess2));
  const lines = power.flatMap((batch) => batch.lines);
  assert.ok(
    lines.some((l) => l.includes('Entity=newSession')),
    '新目录首行不得因缓存漏切而丢失',
  );
});

test('latestSessionDir: 旧会话仍在增长时缓存期内不误切到尚未出现的更新目录', async () => {
  let now = 2_000_000;
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, P(CREATE_GAME) + '\r\n');
  const w = new LogWatcher(
    () => hsDir,
    undefined,
    () => now,
  );
  w.start();
  w.stop();
  await w.catchupIdle();
  assert.equal(w.logsDir, sess);

  now += 300;
  fs.appendFileSync(powerFile, POWER('TAG_CHANGE Entity=old tag=TURN value=2') + '\r\n');
  await tick(w);
  now += 300;
  fs.appendFileSync(powerFile, POWER('TAG_CHANGE Entity=old tag=TURN value=3') + '\r\n');
  await tick(w);
  assert.equal(w.logsDir, sess, '仅旧会话增长不得提前放弃当前目录');
});

/** 让指定文件名的 openSync 持续抛错（其余文件正常）；返回恢复函数 */
function failOpenFor(fileName: string, code: string): () => void {
  const mutableFs = fsDefault as unknown as { openSync: typeof fs.openSync };
  const originalOpen = mutableFs.openSync;
  mutableFs.openSync = ((...args: Parameters<typeof fs.openSync>) => {
    if (String(args[0]).endsWith(fileName)) {
      const error = new Error(`persistent ${code}`) as NodeJS.ErrnoException;
      error.code = code;
      throw error;
    }
    return (originalOpen as (...values: Parameters<typeof fs.openSync>) => number)(...args);
  }) as typeof fs.openSync;
  return () => {
    mutableFs.openSync = originalOpen;
  };
}

test('L-02 initSession: Decks.log 持续 EACCES 不再卡死整条摄入链：其它文件照常追赶，超次数预算后降级进增量并透出', async () => {
  const { hsDir, sess } = makeSession();
  const decksFile = path.join(sess, 'Decks.log');
  fs.writeFileSync(decksFile, `${P('Finding Game With Deck:')}\r\n${P('### 旧卡组')}\r\n`);
  fs.writeFileSync(path.join(sess, 'LoadingScreen.log'), `${LOADING('HUB', 'GAMEPLAY')}\r\n`);
  fs.writeFileSync(path.join(sess, 'Arena.log'), `${P('DraftManager.OnBegin - x')}\r\n`);
  fs.writeFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  const restore = failOpenFor('Decks.log', 'EACCES');
  const watcher = new LogWatcher(() => hsDir);
  const got: { kind: string; catchup: boolean; lines: string[] }[] = [];
  for (const kind of ['power-lines', 'decks-lines', 'loading-lines', 'arena-lines']) {
    watcher.on(kind, (lines: string[], catchup: boolean) => got.push({ kind, catchup, lines }));
  }
  let statusEvents = 0;
  watcher.on('status', () => statusEvents++);
  let catchupEnds = 0;
  watcher.on('power-catchup-end', () => catchupEnds++);
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
    // 首次 tick：Decks 失败，但 Loading / Arena 各自独立完成；Power 等 Decks 收口
    assert.deepEqual(
      got.map((g) => g.kind),
      ['loading-lines', 'arena-lines'],
      'Decks 失败不阻塞 Loading / Arena 的追赶',
    );
    assert.equal(watcher.ingestError, undefined, '预算内重试不报错');
    for (let i = 1; i < CATCHUP_MAX_FAILURES - 1; i++) await tick(watcher);
    assert.equal(catchupEnds, 0, '降级前 Power 仍在等待');
    await tick(watcher); // 第 CATCHUP_MAX_FAILURES 次失败 → 降级
  } finally {
    restore();
  }
  assert.ok(watcher.ingestError, '降级必须透出');
  assert.match(watcher.ingestError!, /Decks\.log: EACCES ×5/);
  assert.ok(statusEvents >= 2, '降级时发 status 让状态页立即刷新');
  const power = got.filter((g) => g.kind === 'power-lines');
  assert.equal(power.length, 1, 'Decks 降级后 Power 追赶随即进行');
  assert.equal(power[0].catchup, true);
  assert.ok(power[0].lines[0].includes(CREATE_GAME));
  assert.equal(catchupEnds, 1);
  assert.equal(got.filter((g) => g.kind === 'decks-lines').length, 0, '跳过的存量 Decks 不重放');

  // 降级后进入增量：故障恢复后新写入的 Decks 行按实时下发，存量不重放
  fs.appendFileSync(decksFile, `${P('Finished Editing Deck:')}\r\n`);
  await tick(watcher);
  const decks = got.filter((g) => g.kind === 'decks-lines');
  assert.equal(decks.length, 1);
  assert.equal(decks[0].catchup, false);
  assert.deepEqual(decks[0].lines, [P('Finished Editing Deck:')]);
  assert.match(watcher.ingestError!, /Decks\.log/, '故障文案保留到会话解除');
});

test('L-02 initSession: Power.log 持续 EIO 超时间预算后降级：存量 Decks 仍整批下发，power-catchup-end 照发', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Decks.log'), `${P('Finding Game With Deck:')}\r\n`);
  fs.writeFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  let now = 1_000_000;
  const restore = failOpenFor('Power.log', 'EIO');
  const watcher = new LogWatcher(
    () => hsDir,
    undefined,
    () => now,
  );
  const got: { kind: string; catchup: boolean; lines: string[] }[] = [];
  for (const kind of ['power-lines', 'decks-lines']) {
    watcher.on(kind, (lines: string[], catchup: boolean) => got.push({ kind, catchup, lines }));
  }
  let catchupEnds = 0;
  watcher.on('power-catchup-end', () => catchupEnds++);
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
    assert.equal(got.length, 0, 'Decks 存量等 Power 追赶交错，Power 失败时不提前下发');
    now += CATCHUP_FAIL_BUDGET_MS - 1;
    await tick(watcher);
    assert.equal(catchupEnds, 0, '时间预算内继续重试');
    now += 1;
    await tick(watcher);
  } finally {
    restore();
  }
  assert.equal(catchupEnds, 1, '降级即结束 Power 追赶阶段');
  assert.deepEqual(
    got.map((g) => g.kind),
    ['decks-lines'],
    '存量 Decks 不因 Power 降级而丢',
  );
  assert.equal(got[0].catchup, true);
  assert.match(watcher.ingestError!, /Power\.log: EIO ×3, catchup skipped/);

  // 增量继续：之后的新对局照常实时下发
  fs.appendFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  await tick(watcher);
  const power = got.filter((g) => g.kind === 'power-lines');
  assert.equal(power.length, 1);
  assert.equal(power[0].catchup, false);

  // 会话解除清空故障文案
  fs.rmSync(path.join(hsDir, 'Logs'), { recursive: true, force: true });
  await tick(watcher);
  assert.equal(watcher.ingestError, undefined);
});

test('logIngestErrorText：watcher 降级与 parser 异常摘要合成，均无则 undefined', async () => {
  assert.equal(logIngestErrorText(undefined, undefined), undefined);
  assert.equal(
    logIngestErrorText('Decks.log: EIO ×5, catchup skipped', undefined),
    'Decks.log: EIO ×5, catchup skipped',
  );
  assert.match(
    logIngestErrorText(undefined, { count: 12, last: 'boom' })!,
    /12 parse errors.*boom/,
  );
  assert.match(logIngestErrorText('a', { count: 1, last: 'b' })!, /^a; Power\.log/);
});

test('L-08 / L-16 initSession: 观战守卫走显式 spectate-guard 事件且抛错仍配对；追赶批 catchupFinal 显式 false', async () => {
  const { hsDir, sess } = makeSession();
  const file = path.join(sess, 'Power.log');
  const create = Buffer.from(P(CREATE_GAME) + '\r\n');
  // CREATE_GAME 之前超过 64MiB 无标记 → 观战状态无法有界确认 → 发 Begin 守卫
  const anchor = 65 * 1024 * 1024;
  const fd = fs.openSync(file, 'w');
  try {
    fs.writeSync(fd, Buffer.from('\n'), 0, 1, anchor - 1);
    fs.writeSync(fd, create, 0, create.length, anchor);
    fs.ftruncateSync(fd, anchor + create.length);
  } finally {
    fs.closeSync(fd);
  }
  type ReadSyncFn = (
    fd: number,
    buffer: Uint8Array,
    offset: number,
    length: number,
    position: number | null,
  ) => number;
  const mutableFs = fsDefault as unknown as { readSync: ReadSyncFn };
  const originalRead = mutableFs.readSync;
  let failOnce = true;
  mutableFs.readSync = (fd, buffer, offset, length, position) => {
    // 只让流式回放的那次读（起点恰为 CREATE_GAME 行首、长度恰为该行）失败一次
    if (failOnce && position === anchor && length === create.length) {
      failOnce = false;
      const error = new Error('stream EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return originalRead(fd, buffer, offset, length, position);
  };
  const watcher = new LogWatcher(() => hsDir);
  const got: { lines: string[]; catchup: boolean; final: boolean | undefined }[] = [];
  const guards: boolean[] = [];
  watcher.on('power-lines', (lines: string[], catchup: boolean, final?: boolean) =>
    got.push({ lines, catchup, final }),
  );
  watcher.on('spectate-guard', (begin: boolean) => guards.push(begin));
  try {
    watcher.start();
    watcher.stop();
    await watcher.catchupIdle();
    assert.equal(
      guards.join(','),
      'true,false',
      '抛错的追赶也必须 Begin/End 配对，否则 spectating 悬挂',
    );
    assert.equal(got.length, 0, '守卫是显式事件，不再合成伪日志行走 power-lines');
    await tick(watcher); // 重试成功
  } finally {
    mutableFs.readSync = originalRead;
  }
  assert.equal(guards.join(','), 'true,false,true,false', '重试仍成对下发守卫');
  assert.deepEqual(
    got.map((g) => g.lines[0]?.includes(CREATE_GAME)),
    [true],
    'power-lines 只承载真实日志行',
  );
  assert.ok(
    got.every((g) => g.catchup === true && g.final === false),
    '追赶期所有 power-lines catchupFinal 显式 false，收尾只由 power-catchup-end 驱动',
  );
});

test('L-16：spectate-guard 直达 Tracker 的显式写入口，不经 power-lines / catchupFinal 默认值', async () => {
  const SRC = path.resolve(__dirname, '../../../src');
  const watcherSrc = fs.readFileSync(path.join(SRC, 'main/hs/logWatcher.ts'), 'utf8');
  const mainSrc = fs.readFileSync(path.join(SRC, 'main/main.ts'), 'utf8');
  const modelSrc = fs.readFileSync(path.join(SRC, 'main/trackerModel.ts'), 'utf8');
  assert.match(watcherSrc, /this\.emit\('spectate-guard', begin\)/);
  // 合成日志行常量与其唯一用法一并删除
  assert.doesNotMatch(watcherSrc, /SPECTATE_CONTROL_(BEGIN|END)_LINE/);
  assert.match(
    mainSrc,
    /watcher\.on\('spectate-guard', \(begin: boolean\) => appCtx\.tracker\.setSpectateGuard\(begin\)\)/,
  );
  // 追赶路径都显式传 catchupFinal，默认 true 已去掉
  assert.match(modelSrc, /return catchupFinal === true;/);
  assert.doesNotMatch(modelSrc, /catchupFinal \?\? true/);
});

test('L-13 initSession / Tail: UTF-8 BOM 在解码出口剥除，首行不丢', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  const filler = POWER(`TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=${'9'.repeat(200)}`);
  fs.writeFileSync(powerFile, `\uFEFF${P(CREATE_GAME)}\r\n${filler}\r\n`);
  fs.writeFileSync(path.join(sess, 'Decks.log'), `\uFEFF${P('Finding Game With Deck:')}\r\n`);
  const { w, power, decks } = await startCapturing(hsDir);
  assert.equal(power.length, 1);
  assert.equal(power[0].lines[0], P(CREATE_GAME), 'catchup 首行无 BOM');
  assert.equal(decks[0]?.lines[0], P('Finding Game With Deck:'), '整读追赶首行无 BOM');

  // 文件被截断重建（变短 → 从 0 起增量读）时同样剥除
  const short = POWER('TAG_CHANGE Entity=GameEntity tag=TURN value=1');
  fs.writeFileSync(powerFile, `\uFEFF${short}\r\n`);
  await tick(w);
  assert.equal(power.length, 2);
  assert.deepEqual(power[1].lines, [short], 'Tail 首块无 BOM');
});

test('L-24 interleaveDecksIntoBatches：三十万行同类批次合并不因参数展开栈溢出', async () => {
  const big = Array.from({ length: 300_000 }, () => POWER('TAG_CHANGE Entity=1 tag=TURN value=1'));
  const out = interleaveDecksIntoBatches(
    [
      { kind: 'power-lines', lines: [POWER(CREATE_GAME)] },
      { kind: 'power-lines', lines: big },
    ],
    [P('Finding Game With Deck:')],
  );
  assert.equal(
    out.reduce((sum, batch) => sum + batch.lines.length, 0),
    300_002,
  );
});

test('L-25 lineExceedsBytes / Tail：超长行按 UTF-8 字节而非字符数判定', async () => {
  assert.equal(lineExceedsBytes('x'.repeat(10), 10), false);
  assert.equal(lineExceedsBytes('x'.repeat(11), 10), true);
  assert.equal(lineExceedsBytes('中'.repeat(4), 10), true, '4 个中文 = 12 字节');
  assert.equal(lineExceedsBytes('中'.repeat(3), 10), false);

  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, '');
  const { w, power } = await startCapturing(hsDir);
  const tooLong = P('中'.repeat(400 * 1024)); // ≈1.2 MiB，字符数 < 1 MiB
  const okLong = P('中'.repeat(300 * 1024)); // ≈0.9 MiB
  fs.appendFileSync(powerFile, `${tooLong}\n${okLong}\n`);
  await tick(w);
  assert.equal(power.length, 1);
  assert.deepEqual(
    power[0].lines.map((l) => l.length),
    [okLong.length],
    '超 1 MiB 字节的行丢弃，未超的保留',
  );
});

test('L-26 LoadingScreenParser：只取 currMode，prevMode 不再捕获', async () => {
  const parser = new LoadingScreenParser();
  const seen: string[] = [];
  parser.onChange = (scene) => seen.push(scene);
  parser.handleLine(LOADING('HUB', 'GAMEPLAY'));
  parser.handleLine(LOADING('GAMEPLAY', 'GAMEPLAY'));
  parser.handleLine(LOADING('GAMEPLAY', 'HUB'));
  assert.deepEqual(seen, ['GAMEPLAY', 'HUB']);
  assert.equal(parser.scene, 'HUB');
});

test('L-06 interleaveDecksIntoBatches：Decks 发完后不再逐行算时间，剩余行照原序原样透传', async () => {
  const anchor = new Date(2026, 7, 14, 12, 0, 0).getTime();
  const tail = [
    'D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=1',
    // 无时间前缀 / 时间乱序的行在跳过分支下同样不得被丢弃或重排
    'GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=2',
    'D 09:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=3',
  ];
  const power = ['D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME', ...tail];
  const merged = interleaveDecksIntoBatches(
    [{ kind: 'power-lines', lines: power }],
    ['D 09:59:00.0000000 Decks - deck=A'],
    anchor,
    anchor,
    anchor,
  );
  assert.deepEqual(
    merged.map((batch) => batch.kind),
    ['decks-lines', 'power-lines'],
  );
  assert.deepEqual(merged[1].lines, power, 'Decks 发完后的行原序原样');

  // 完全没有 Decks 时是恒等映射（同一条跳过分支的极端情形），且返回的是副本
  const batches = [
    { kind: 'power-lines' as const, lines: power },
    { kind: 'loading-lines' as const, lines: [LOADING('HUB', 'GAMEPLAY')] },
  ];
  const none = interleaveDecksIntoBatches(batches, [], anchor, anchor, anchor);
  assert.deepEqual(none, [
    { kind: 'power-lines', lines: power },
    { kind: 'loading-lines', lines: [LOADING('HUB', 'GAMEPLAY')] },
  ]);
  assert.notEqual(none[0].lines, batches[0].lines, '不得把调用方的数组直接透出');
});

test('P2-14: 增量读被独占（EBUSY）时连续失败达阈值即经 ingestError 透出，恢复后清空', async () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, `${P(CREATE_GAME)}\r\n`);
  const watcher = new LogWatcher(() => hsDir);
  let statuses = 0;
  watcher.on('status', () => statuses++);
  watcher.start(); // 首次 tick：追赶完成，进入增量模式
  watcher.stop();
  await watcher.catchupIdle();
  assert.equal(watcher.ingestError, undefined, '前置：追赶正常，无故障');

  // 增量阶段文件继续增长，但被杀软 / 备份软件独占 → openSync EBUSY
  fs.appendFileSync(powerFile, `${POWER('TAG_CHANGE Entity=x tag=y value=1')}\r\n`);
  const mutableFs = fsDefault as unknown as { openSync: typeof fs.openSync };
  const originalOpen = mutableFs.openSync;
  let busy = true;
  mutableFs.openSync = ((...args: Parameters<typeof fs.openSync>) => {
    if (busy && String(args[0]).endsWith('Power.log')) {
      const error = new Error('locked by another process') as NodeJS.ErrnoException;
      error.code = 'EBUSY';
      throw error;
    }
    return (originalOpen as (...v: Parameters<typeof fs.openSync>) => number)(...args);
  }) as typeof fs.openSync;
  const warn = console.warn;
  const warnings: string[] = [];
  console.warn = (...args: unknown[]) => warnings.push(args.map(String).join(' '));
  try {
    const before = statuses;
    await tick(watcher);
    await tick(watcher);
    assert.equal(watcher.ingestError, undefined, '阈值以下不打扰（瞬时独占常自愈）');
    await tick(watcher);
    assert.match(
      watcher.ingestError ?? '',
      /Power\.log: EBUSY ×3, incremental read failing/,
      '增量读持续失败必须像追赶降级一样进 ingestError',
    );
    assert.ok(statuses > before, '必须 emit status 让状态页立刻刷新');
    assert.ok(warnings.some((w) => /incremental read failing/.test(w)));
    // 稳态不重复打扰
    const steady = statuses;
    await tick(watcher);
    assert.equal(statuses, steady, '同一故障签名不重复 emit');
  } finally {
    console.warn = warn;
    busy = false;
    mutableFs.openSync = originalOpen;
  }
  await tick(watcher);
  assert.equal(watcher.ingestError, undefined, '恢复一次即清零');
});

test('P2-14: 文件不存在（ENOENT）不算读故障，也不被计入 ingestError', async () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(path.join(sess, 'Power.log'), `${P(CREATE_GAME)}\r\n`);
  // Decks/LoadingScreen/Arena 三个文件都不存在
  const watcher = new LogWatcher(() => hsDir);
  watcher.start();
  watcher.stop();
  await watcher.catchupIdle();
  await tick(watcher);
  await tick(watcher);
  await tick(watcher);
  await tick(watcher);
  assert.equal(watcher.ingestError, undefined, '缺文件是常态，不得刷成摄入故障');
});
