import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  findLineStart,
  LogWatcher,
  mergePowerLoadingLines,
  interleaveDecksIntoBatches,
  deckLineDueAt,
  splitCatchupLogLines,
  wholeCatchupStart,
  MAX_WHOLE_CATCHUP_BYTES,
} from '../hs/logWatcher';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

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

/** 触发一次内部轮询（tick 为私有方法，测试用途） */
function tick(w: LogWatcher): void {
  (w as unknown as { tick(): void }).tick();
}

function startCapturing(hsDir: string): { w: LogWatcher; power: Captured[]; decks: Captured[] } {
  const w = new LogWatcher(() => hsDir);
  const power: Captured[] = [];
  const decks: Captured[] = [];
  w.on('power-lines', (lines: string[], catchup: boolean) => power.push({ lines, catchup }));
  w.on('decks-lines', (lines: string[], catchup: boolean) => decks.push({ lines, catchup }));
  w.start(); // 首次 tick 同步执行 → initSession + 追赶
  w.stop(); // 后续轮询改为测试里手动 tick，保证确定性
  return { w, power, decks };
}

test('initSession: 只从最后一局 CREATE_GAME 追赶，大文件走分块反向扫描', () => {
  const { hsDir, sess } = makeSession();
  // 旧对局内容（不应出现在追赶结果里）
  const oldLine = P('GameState.DebugPrintPower() - TAG_CHANGE Entity=old filler') + '\r\n';
  const before = P(CREATE_GAME) + '\r\n' + oldLine.repeat(1200); // ≈110KB 旧内容
  // 最后一局：CREATE_GAME 之后再写 >128KB（约 1600 行），
  // 迫使反向扫描 CREATE_GAME 时跨越多个 64KB 分块
  const afterCount = 1600;
  const afterLine =
    P('GameState.DebugPrintPower() - TAG_CHANGE Entity=cur tag=TURN value=1') + '\r\n';
  const power = before + P(CREATE_GAME) + '\r\n' + afterLine.repeat(afterCount);
  fs.writeFileSync(path.join(sess, 'Power.log'), power);

  const { power: got } = startCapturing(hsDir);
  const lines = got.flatMap((batch) => batch.lines);
  assert.ok(got.length > 1, '超过分块上限的当前局应流式分批发出');
  assert.ok(got.every((batch) => batch.catchup));
  assert.equal(lines.length, 1 + afterCount, 'CREATE_GAME 行 + 之后全部行');
  assert.ok(lines[0].includes(CREATE_GAME));
  assert.ok(
    lines.every((l) => !l.includes('old filler')),
    '不应包含最后一局之前的内容',
  );
});

test('initSession: 分块 Power catchup 完整结束前不因 HUB 场景提前清理', () => {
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
  assert.equal(recorded.length, 1);
  assert.equal(tracker.gameVM().inGame, false);
});

test('initSession: 追赶停在行边界，未完成行由增量阶段完整拼出（不丢行）', () => {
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

  const { w, power: got } = startCapturing(hsDir);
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
  tick(w);
  assert.equal(got.length, 2);
  assert.equal(got[1].catchup, false);
  assert.deepEqual(got[1].lines, [
    'D 10:00:02.0000000 TAG_CHANGE Entity=b tag=T value=2',
    P('TAG_CHANGE Entity=c tag=T value=3'),
  ]);
});

test('findLineStart: marker 位于扫描下界内但日志前缀跨界时回看完整行首', () => {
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

test('findLineStart: 超出额外回看窗口时返回未知而非伪造行首', () => {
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

test('initSession: Power catchup 瞬时 EIO 后重试，历史内容不降级为实时流', () => {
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
    assert.equal(got.length, 0);
  } finally {
    mutableFs.readSync = originalRead;
  }
  tick(watcher);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, true);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('initSession: Loading catchup 瞬时 EIO 后整批仍按 catchup 重试', () => {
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
    assert.equal(got.length, 0);
  } finally {
    mutableFs.readSync = originalRead;
  }
  tick(watcher);
  assert.deepEqual(got, [
    { kind: 'loading', catchup: true },
    { kind: 'power', catchup: true },
  ]);
});

test('initSession: 没有 CREATE_GAME 时不追赶，仅从记录大小起增量', () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, P('LoadingScreen noise without game') + '\r\n');

  const { w, power: got } = startCapturing(hsDir);
  assert.equal(got.length, 0, '无 CREATE_GAME 不应有追赶事件');

  fs.appendFileSync(powerFile, P(CREATE_GAME) + '\r\n');
  tick(w);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, false);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('initSession: 无 CREATE_GAME 但含实体快照（崩溃重连）→ 从 GameEntity 锚点追赶', () => {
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

  const { w, power: got } = startCapturing(hsDir);
  assert.equal(got.length, 1, '快照存量应整档追赶');
  assert.equal(got[0].catchup, true);
  assert.equal(got[0].lines.length, 5);
  assert.ok(got[0].lines[0].includes('GameEntity EntityID=1'));

  // 追赶后进入增量：后续写入照常读到
  fs.appendFileSync(
    powerFile,
    P('GameState.DebugPrintPower() - TAG_CHANGE Entity=1 tag=TURN value=8') + '\r\n',
  );
  tick(w);
  assert.equal(got.length, 2);
  assert.equal(got[1].catchup, false);
});

test('initSession: 稀疏大快照固定上限流式读取，尾部半行留给 Tail', () => {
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

  let capture: ReturnType<typeof startCapturing>;
  try {
    capture = startCapturing(hsDir);
  } finally {
    mutableFs.readSync = originalReadSync;
  }

  const catchupLines = capture.power.flatMap((batch) => batch.lines);
  assert.equal(maxRequested <= 64 * 1024, true, `单次读取不得超过 64KiB（实际 ${maxRequested}）`);
  assert.equal(catchupLines.length, 2, '尾部半行不应在追赶阶段发出');
  assert.ok(catchupLines[0].includes('GameEntity EntityID=1'));

  fs.appendFileSync(powerFile, '8\r\n');
  tick(capture.w);
  const liveLines = capture.power.filter((batch) => !batch.catchup).flatMap((batch) => batch.lines);
  assert.deepEqual(liveLines, [POWER('TAG_CHANGE Entity=1 tag=TURN value=8')]);
});

test('initSession: CREATE_GAME 之前的观战标记先单独回放（观战会话中途启动）', () => {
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

  const { power: got } = startCapturing(hsDir);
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
  const { power: got2 } = startCapturing(hsDir2);
  assert.equal(got2.length, 1, '已退出观战不回放标记');
  assert.ok(got2[0].lines[0].includes(CREATE_GAME));
});

test('initSession: 观战 Begin 距最新 CREATE_GAME 超过 8MiB 仍保守识别', () => {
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
  const { power } = startCapturing(hsDir);
  assert.ok(power[0]?.lines[0]?.includes('Begin Spectating'));
  assert.ok(power.flatMap((batch) => batch.lines).some((line) => line.includes(CREATE_GAME)));
});

test('wholeCatchupStart / splitCatchupLogLines：整读上限与 NUL/超长行过滤', () => {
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

test('initSession: Decks 追赶丢弃 NUL 行且保留后续增量', () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(
    path.join(sess, 'Decks.log'),
    P('Finding Game With Deck...') + '\r\n' + 'bad\0deck-line\r\n' + P('### 我的卡组') + '\r\n',
  );
  const { decks } = startCapturing(hsDir);
  const lines = decks.flatMap((batch) => batch.lines);
  assert.equal(lines.length, 2);
  assert.ok(lines.every((line) => !line.includes('\0')));
  assert.ok(lines[0].includes('Finding Game'));
  assert.ok(lines[1].includes('我的卡组'));
});

test('initSession: 其余日志整档追赶；缺失文件容错并可后续增量', () => {
  const { hsDir, sess } = makeSession();
  fs.writeFileSync(
    path.join(sess, 'Decks.log'),
    P('Finding Game With Deck...') + '\r\n' + P('### 我的卡组') + '\r\n',
  );
  // Power.log / Arena.log / LoadingScreen.log 都不存在

  const { w, power, decks } = startCapturing(hsDir);
  assert.equal(decks.length, 1);
  assert.equal(decks[0].catchup, true);
  assert.equal(decks[0].lines.length, 2);
  assert.equal(power.length, 0);

  // 之后炉石才创建 Power.log：增量轮询应从头读到
  fs.writeFileSync(path.join(sess, 'Power.log'), P(CREATE_GAME) + '\r\n');
  tick(w);
  assert.equal(power.length, 1);
  assert.equal(power[0].catchup, false);
  assert.ok(power[0].lines[0].includes(CREATE_GAME));
});

test('initSession: Decks 与 Power catchup 按时间交错，结束后的编辑不提前绑定', () => {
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
  assert.deepEqual(order, ['deck-A', 'create', 'complete', 'deck-B']);
});

test('deckLineDueAt：无时间事件不提前带时间的 Decks；同时刻 Decks 在前', () => {
  assert.equal(deckLineDueAt(null, null), true);
  assert.equal(deckLineDueAt(10, null), false);
  assert.equal(deckLineDueAt(null, 10), true);
  assert.equal(deckLineDueAt(10, 10), true);
  assert.equal(deckLineDueAt(9, 10), true);
  assert.equal(deckLineDueAt(11, 10), false);
});

test('interleaveDecksIntoBatches：与 catchup 同口径，局前卡组在 CREATE 前、局后编辑在 COMPLETE 后', () => {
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

test('tick: 实时增量 Decks 与 Power 按时间交错，不整批 Decks 先发', () => {
  const { hsDir, sess } = makeSession();
  const decksFile = path.join(sess, 'Decks.log');
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(decksFile, '');
  fs.writeFileSync(powerFile, '');
  const { w } = startCapturing(hsDir);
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
  tick(w);
  assert.deepEqual(order, ['deck-A', 'create', 'complete', 'deck-B']);
});

test('initSession: Decks 前缀无时间行继承后续时间而不提前到当前对局前', () => {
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
  assert.deepEqual(order, ['power', 'decks']);
});

test('mergePowerLoadingLines: 无标准时间戳的续行继承文件邻近时间', () => {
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

test('mergePowerLoadingLines: 整批 Power 无时间戳时 COMPLETE 仍先于离场', () => {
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

test('mergePowerLoadingLines: 同日超过 12 小时的积压不误判跨午夜', () => {
  const power = [POWER_AT('08:00:00.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('21:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 同日凌晨 COMPLETE 到晚间离场不误判跨午夜', () => {
  const power = [POWER_AT('05:00:00.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('23:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 同日凌晨 CREATE 到晚间离场不靠事件优先级猜跨午夜', () => {
  const power = [POWER_AT('05:00:00.0000000', 'CREATE_GAME')];
  const loading = [LOADING_AT('23:00:00.0000000', 'GAMEPLAY', 'HUB')];
  assert.deepEqual(
    mergePowerLoadingLines(power, loading).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 深夜到凌晨仍按跨午夜排序', () => {
  const power = [POWER_AT('23:59:59.0000000', 'TAG_CHANGE Entity=1 tag=STATE value=COMPLETE')];
  const loading = [LOADING_AT('00:00:01.0000000', 'GAMEPLAY', 'HUB')];
  const anchor = new Date(2026, 7, 14, 0, 0, 2).getTime();
  assert.deepEqual(
    mergePowerLoadingLines(power, loading, anchor, anchor).map((batch) => batch.kind),
    ['power-lines', 'loading-lines'],
  );
});

test('mergePowerLoadingLines: 部分无时间 COMPLETE 不被稍后 Power 时间回填到离场之后', () => {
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

test('mergePowerLoadingLines: 从前行继承时间的无时间 CREATE 保持同文件顺序', () => {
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

test('mergePowerLoadingLines: 十五万行不会因参数展开栈溢出', () => {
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

test('incremental: 非离场 Loading 保持原顺序，GAMEPLAY 离场让 Power COMPLETE 先处理', () => {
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
  tick(watcher);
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
  tick(watcher);

  assert.deepEqual(order, ['power', 'loading'], '同轮离场必须晚于 Power COMPLETE');
  assert.equal(recorded.length, 1, 'COMPLETE 应在 tracker 清理前完成战绩结算');
});

test('incremental: 同一 poll 跨局时按时间交错，旧离场不清掉新 CREATE_GAME', () => {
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
  tick(watcher);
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
  tick(watcher);

  assert.deepEqual(order, ['power', 'loading', 'power']);
  assert.equal(tracker.scene, 'GAMEPLAY');
  assert.equal(tracker.gameVM().inGame, true, '旧局离场后发生的新局开始不得被回头清空');
});

test('Tail: 实时无换行超长行有界丢弃，后续完整行仍可恢复', () => {
  const { hsDir, sess } = makeSession();
  const powerFile = path.join(sess, 'Power.log');
  fs.writeFileSync(powerFile, '');
  const watcher = new LogWatcher(() => hsDir);
  const got: Captured[] = [];
  watcher.on('power-lines', (lines: string[], catchup: boolean) => got.push({ lines, catchup }));
  watcher.start();
  watcher.stop();

  fs.appendFileSync(powerFile, 'x'.repeat(2 * 1024 * 1024));
  tick(watcher);
  const tail = (
    watcher as unknown as {
      tails: { remainder: Buffer; droppingOversizedLine: boolean }[];
    }
  ).tails[0];
  assert.ok(tail.remainder.length <= 1024 * 1024);
  assert.equal(tail.droppingOversizedLine, true);
  assert.equal(got.length, 0);

  fs.appendFileSync(powerFile, `\n${P(CREATE_GAME)}\n`);
  tick(watcher);
  assert.equal(got.length, 1);
  assert.equal(got[0].catchup, false);
  assert.ok(got[0].lines[0].includes(CREATE_GAME));
});

test('tick: hsPath 消失或切到无会话根时解除旧 session/tails 并发 status', () => {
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
  assert.equal(sessions, 1);
  assert.equal(watcher.logsDir, sess);

  const beforeMissing = statuses;
  const beforeDetached = detached;
  activeHsDir = '';
  tick(watcher);
  assert.equal(watcher.logsDir, undefined);
  assert.equal(statuses, beforeMissing + 1, '路径消失应发一次 status');
  assert.equal(detached, beforeDetached + 1, '路径消失应发一次 session-detached');
  tick(watcher);
  assert.equal(statuses, beforeMissing + 1, '持续缺失不应重复发 status');
  assert.equal(detached, beforeDetached + 1, '持续缺失不应重复发 session-detached');

  activeHsDir = hsDir;
  tick(watcher);
  assert.equal(sessions, 2, '恢复同一路径也必须重新初始化，而非复用旧 tails');

  const emptyHsDir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-lw-empty-'));
  fs.mkdirSync(path.join(emptyHsDir, 'Logs'));
  const beforeEmptyRoot = statuses;
  const beforeEmptyDetached = detached;
  activeHsDir = emptyHsDir;
  tick(watcher);
  assert.equal(watcher.logsDir, undefined);
  assert.equal(statuses, beforeEmptyRoot + 1, '切到无会话日志根应发 status');
  assert.equal(detached, beforeEmptyDetached + 1, '切到无会话日志根应发 session-detached');
});

test('latestSessionDir: 旧会话静止 + 新目录出现 → 缓存期内及时切换且首行不丢', () => {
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
  assert.equal(w.logsDir, sess);
  assert.equal(sessions[0], sess);

  const sess2 = path.join(hsDir, 'Logs', 'Hearthstone_2026_08_13_10_00_01');
  fs.mkdirSync(sess2);
  const firstLine = POWER('TAG_CHANGE Entity=newSession tag=TURN value=1');
  fs.writeFileSync(path.join(sess2, 'Power.log'), P(CREATE_GAME) + '\r\n' + firstLine + '\r\n');

  now += 200;
  tick(w);
  now += 200;
  tick(w);
  now += 200;
  tick(w);

  assert.equal(w.logsDir, sess2, '缓存 4s 内也应切到新会话');
  assert.ok(sessions.includes(sess2));
  const lines = power.flatMap((batch) => batch.lines);
  assert.ok(
    lines.some((l) => l.includes('Entity=newSession')),
    '新目录首行不得因缓存漏切而丢失',
  );
});

test('latestSessionDir: 旧会话仍在增长时缓存期内不误切到尚未出现的更新目录', () => {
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
  assert.equal(w.logsDir, sess);

  now += 300;
  fs.appendFileSync(powerFile, POWER('TAG_CHANGE Entity=old tag=TURN value=2') + '\r\n');
  tick(w);
  now += 300;
  fs.appendFileSync(powerFile, POWER('TAG_CHANGE Entity=old tag=TURN value=3') + '\r\n');
  tick(w);
  assert.equal(w.logsDir, sess, '仅旧会话增长不得提前放弃当前目录');
});
