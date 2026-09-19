import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  PendingMatchSpill,
  classifyMatchWriteFailure,
  isPermanentMatchWriteError,
  pendingMatchKey,
} from '../pendingMatches';
import type { MatchRecord } from '../types';

type RawPower = { onPower: (ev: unknown) => void };

function makeTracker(): Tracker {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.matchRetryMs = 1;
  tracker.postGameClearMs = 60_000;
  return tracker;
}

/** 走完一局：gameStart（可带 logTime → sourceKey）→ gameMeta → gameOver */
function playOne(tracker: Tracker, opts: { startLogTime?: string; result?: string } = {}): void {
  const onPower = (tracker as unknown as RawPower).onPower.bind(tracker);
  onPower({ type: 'gameStart', logTime: opts.startLogTime ?? '10:00:00.0000000' });
  onPower({ type: 'gameMeta', gameType: 'GT_RANKED', formatType: 'FT_STANDARD' });
  onPower({
    type: 'gameOver',
    result: opts.result ?? 'WON',
    turns: 5,
    localResolved: true,
    logTime: '10:05:00.0000000',
  });
}

function tmpSpill(t: { after(fn: () => void): void }): PendingMatchSpill {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-pending-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return new PendingMatchSpill(path.join(dir, 'pending-matches.json'));
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test('T-04：非法记录（appendUnique throw invalid）判永久失败，不进重试队列、透出 failed', (t) => {
  const tracker = makeTracker();
  t.after(() => tracker.dispose());
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  let calls = 0;
  tracker.onMatch = () => {
    calls++;
    throw new Error('invalid match record');
  };
  playOne(tracker);
  assert.equal(calls, 1);
  assert.equal(tracker.pendingMatchWrites.length, 0, '永久失败不得排队');
  assert.equal(tracker.failedMatchWrites.length, 1);
  assert.equal(tracker.failedMatchWrites[0].reason, 'invalid');
  assert.deepEqual(tracker.pendingMatchWritesVM(), { retrying: 0, failed: 1 });
  assert.equal(tracker.matchRetryTimer, null, '无可重试项不得挂定时器');
});

test('T-04：可重试失败限次——超过 maxMatchWriteAttempts 转 failed(exhausted) 并停止重试', async (t) => {
  const tracker = makeTracker();
  t.after(() => tracker.dispose());
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  tracker.maxMatchWriteAttempts = 3;
  let calls = 0;
  tracker.onMatch = () => {
    calls++;
    throw new Error('mock ENOSPC');
  };
  playOne(tracker);
  assert.equal(tracker.pendingMatchWrites.length, 1);
  assert.equal(tracker.pendingMatchWritesVM()?.retrying, 1);
  await wait(60);
  assert.equal(calls, 3, '首投 + 2 次重试后耗尽');
  assert.equal(tracker.pendingMatchWrites.length, 0);
  assert.equal(tracker.failedMatchWrites.length, 1);
  assert.equal(tracker.failedMatchWrites[0].reason, 'exhausted');
  assert.equal(tracker.matchRetryTimer, null);
  await wait(20);
  assert.equal(calls, 3, '耗尽后不再重试');
});

test('T-04：队列按 sourceKey 去重、超过 maxPendingMatchWrites 最旧转 failed(overflow)', (t) => {
  const tracker = makeTracker();
  t.after(() => tracker.dispose());
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  tracker.maxPendingMatchWrites = 2;
  tracker.onMatch = () => {
    throw new Error('mock EPERM');
  };
  // 同一 sourceKey（同会话 + 同 CREATE_GAME 时刻）重放两次 → 只排一条
  playOne(tracker, { startLogTime: '10:00:00.0000000' });
  playOne(tracker, { startLogTime: '10:00:00.0000000' });
  assert.equal(tracker.pendingMatchWrites.length, 1, 'sourceKey 相同必须去重');
  playOne(tracker, { startLogTime: '11:00:00.0000000' });
  playOne(tracker, { startLogTime: '12:00:00.0000000' });
  assert.equal(tracker.pendingMatchWrites.length, 2, '队列限长');
  assert.equal(tracker.failedMatchWrites.length, 1);
  assert.equal(tracker.failedMatchWrites[0].reason, 'overflow');
  const keys = tracker.pendingMatchWrites.map((item) => pendingMatchKey(item.record));
  assert.equal(new Set(keys).size, 2);
  assert.ok(
    !keys.includes(pendingMatchKey(tracker.failedMatchWrites[0].record)),
    '最旧的一条已出队',
  );
});

test('T-02：dispose 把仍失败的战绩 spill 到文件；新进程 replay 重投并保留 attempts', async (t) => {
  const spill = tmpSpill(t);
  const tracker = makeTracker();
  tracker.matchSpill = spill;
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  tracker.onMatch = () => {
    throw new Error('mock ENOSPC');
  };
  playOne(tracker);
  await wait(10);
  const attemptsBefore = tracker.pendingMatchWrites[0].attempts;
  assert.ok(attemptsBefore >= 2, '进程内已重试过');
  tracker.dispose();
  assert.ok(fs.existsSync(spill.file), '退出前必须落盘');
  const onDisk = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    v: number;
    pending: { attempts: number; record: MatchRecord }[];
  };
  assert.equal(onDisk.v, 1);
  assert.equal(onDisk.pending.length, 1);
  assert.equal(onDisk.pending[0].record.result, 'WON');
  assert.ok(onDisk.pending[0].attempts >= attemptsBefore);

  // 下次启动：磁盘可写了 → 重投成功，spill 文件清空
  const next = makeTracker();
  next.matchSpill = spill;
  const saved: { record: MatchRecord; catchup: boolean }[] = [];
  next.onMatch = (record, context) => {
    saved.push({ record, catchup: context.catchup });
  };
  next.replayPendingMatchSpill();
  assert.equal(saved.length, 1);
  assert.equal(saved[0].record.result, 'WON');
  assert.equal(saved[0].catchup, true, '重投按 catchup 语义，不重放实时副作用');
  assert.equal(next.pendingMatchWrites.length, 0);
  assert.equal(next.pendingMatchWritesVM(), undefined);
  // P1-1：「全空即删」不再是 write() 的隐式副作用——留下空队列文件即可
  assert.equal(fs.existsSync(spill.file), true);
  const emptied = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    pending: unknown[];
    failed: unknown[];
  };
  assert.deepEqual(emptied.pending, [], '全部投递成功后队列清空');
  assert.deepEqual(emptied.failed, []);
  next.dispose();
});

test('T-02：replay 时仍失败的继续限次，failed 列表跨启动保留并透出', async (t) => {
  const spill = tmpSpill(t);
  const first = makeTracker();
  first.matchSpill = spill;
  first.maxMatchWriteAttempts = 4;
  first.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  first.onMatch = (record) => {
    throw new Error(record.result === 'LOST' ? 'invalid match record' : 'mock ENOSPC');
  };
  playOne(first, { startLogTime: '10:00:00.0000000', result: 'WON' });
  playOne(first, { startLogTime: '11:00:00.0000000', result: 'LOST' });
  first.dispose();
  const onDisk = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    pending: unknown[];
    failed: { reason: string }[];
  };
  assert.equal(onDisk.pending.length, 1);
  assert.equal(onDisk.failed.length, 1);
  assert.equal(onDisk.failed[0].reason, 'invalid');

  const next = makeTracker();
  next.matchSpill = spill;
  next.maxMatchWriteAttempts = 4;
  next.onMatch = () => {
    throw new Error('mock ENOSPC');
  };
  next.replayPendingMatchSpill();
  const vm = next.pendingMatchWritesVM();
  assert.ok(vm);
  assert.equal(vm.failed, 1, '上次的永久失败仍计入');
  assert.equal(vm.retrying, 1);
  await wait(60);
  assert.equal(next.pendingMatchWrites.length, 0, '跨启动累计到上限后不再重试');
  assert.equal(next.failedMatchWrites.length, 2);
  next.dispose();
  const after = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as { failed: unknown[] };
  assert.equal(after.failed.length, 2);
});

test('T-02：spill 文件损坏 → 备份为 .corrupt 并透出 spillError；写失败也透出', (t) => {
  const spill = tmpSpill(t);
  fs.writeFileSync(spill.file, '{not json');
  const tracker = makeTracker();
  tracker.matchSpill = spill;
  tracker.onMatch = () => {};
  tracker.replayPendingMatchSpill();
  const vm = tracker.pendingMatchWritesVM();
  assert.ok(vm?.spillError, '损坏必须透出');
  assert.ok(
    fs.readdirSync(path.dirname(spill.file)).some((name) => name.includes('.corrupt-')),
    '原文件已备份',
  );
  tracker.dispose();

  // 写失败：把文件路径指向一个目录
  const dir = path.dirname(spill.file);
  const bad = new PendingMatchSpill(dir);
  const t2 = makeTracker();
  t2.matchSpill = bad;
  t2.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  t2.onMatch = () => {
    throw new Error('mock ENOSPC');
  };
  playOne(t2);
  const persist = t2.flushPersistence();
  assert.equal(persist.ok, false, 'spill 失败不得让备份当成完整成功');
  assert.ok(persist.spillError);
  assert.ok(t2.pendingMatchWritesVM()?.spillError, '写失败必须透出 spillError');
  t2.dispose();
});

test('X-04：discardPendingMatchWrites 清空内存队列与定时器；之后 flush / dispose / 重投都不写回旧记录', async (t) => {
  const spill = tmpSpill(t);
  const tracker = makeTracker();
  tracker.matchSpill = spill;
  tracker.maxMatchWriteAttempts = 3;
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_00_00');
  const appended: MatchRecord[] = [];
  let writable = false;
  tracker.onMatch = (record) => {
    if (record.result === 'LOST') throw new Error('invalid match record');
    if (!writable) throw new Error('mock ENOSPC');
    appended.push(record);
  };
  // 一条可重试（进 pending）+ 一条永久失败（进 failed）
  playOne(tracker, { startLogTime: '10:00:00.0000000', result: 'WON' });
  playOne(tracker, { startLogTime: '11:00:00.0000000', result: 'LOST' });
  assert.equal(tracker.pendingMatchWrites.length, 1);
  assert.equal(tracker.failedMatchWrites.length, 1);
  assert.ok(tracker.matchRetryTimer, '有可重试项时应挂着定时器');
  // 模拟队列已 spill 到磁盘（直接写文件，保留进程内重试定时器以复现 X-04 的重投路径）
  assert.equal(spill.write(tracker.pendingMatchWrites, tracker.failedMatchWrites), undefined);
  const spilled = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    pending: unknown[];
    failed: unknown[];
  };
  assert.equal(spilled.pending.length, 1);
  assert.equal(spilled.failed.length, 1);

  // 模拟 clearAll 成功后（文件已被 store 备份并清空）的收尾
  fs.rmSync(spill.file);
  assert.ok(tracker.matchRetryTimer, '丢弃前定时器仍在挂着');
  tracker.discardPendingMatchWrites();
  assert.equal(tracker.pendingMatchWrites.length, 0);
  assert.equal(tracker.failedMatchWrites.length, 0);
  assert.equal(tracker.matchRetryTimer, null, '重试定时器必须一并取消');
  assert.equal(tracker.matchRetryAttempt, 0);
  assert.equal(tracker.pendingMatchWritesVM(), undefined, '状态页「挂起战绩」归零');

  // 磁盘随后可写：原定时器若没被取消，会把旧 WON 记录 append 回刚清空的库
  writable = true;
  await wait(30);
  assert.deepEqual(appended, [], '丢弃后不得再重投旧记录');

  // 显式冲刷 / 退出 spill：空队列写成空结构，不含旧记录
  assert.equal(tracker.flushPersistence().ok, true);
  const afterFlush = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    pending: unknown[];
    failed: unknown[];
  };
  assert.deepEqual(afterFlush.pending, []);
  assert.deepEqual(afterFlush.failed, []);
  tracker.dispose();
  const afterDispose = JSON.parse(fs.readFileSync(spill.file, 'utf8')) as {
    pending: unknown[];
    failed: unknown[];
  };
  assert.deepEqual(afterDispose.pending, [], 'dispose 不得把旧记录写回');
  assert.deepEqual(afterDispose.failed, []);
  assert.deepEqual(appended, [], 'dispose 内的再投递也不得触及旧记录');
});

test('pendingMatches：错误分类与去重键', () => {
  assert.equal(isPermanentMatchWriteError(new Error('invalid match record')), true);
  assert.equal(isPermanentMatchWriteError(new Error('ENOSPC: no space')), false);
  assert.equal(isPermanentMatchWriteError('string'), false);
  assert.deepEqual(classifyMatchWriteFailure(new Error('invalid match record'), 0, 5), {
    outcome: 'permanent',
    reason: 'invalid',
  });
  assert.deepEqual(classifyMatchWriteFailure(new Error('EPERM'), 0, 5), { outcome: 'retry' });
  assert.deepEqual(classifyMatchWriteFailure(new Error('EPERM'), 4, 5), {
    outcome: 'permanent',
    reason: 'exhausted',
  });
  const base: MatchRecord = {
    ts: 1,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    myPlayed: [],
    oppPlayed: [],
  };
  assert.equal(pendingMatchKey({ ...base, sourceKey: 'abc' }), 'source:abc');
  assert.equal(
    pendingMatchKey({ ...base, sourceKey: 'abc', turns: 9 }),
    pendingMatchKey({ ...base, sourceKey: 'abc' }),
    'sourceKey 相同即同一局，不看其它字段',
  );
  assert.notEqual(pendingMatchKey(base), pendingMatchKey({ ...base, ts: 2 }));
});

test('P1-1：spill 读 I/O 失败时既不删除也不覆盖原文件（读失败 ≠ 空队列）', (t) => {
  const spill = tmpSpill(t);
  const record: MatchRecord = {
    ts: 1,
    sourceKey: 'keep-me',
    result: 'WON',
    turns: 1,
    durationSec: 1,
  };
  const body = JSON.stringify({
    v: 1,
    pending: [{ record, context: { catchup: true }, attempts: 1 }],
    failed: [{ record: { ...record, sourceKey: 'lost-one' }, reason: 'exhausted', at: 1 }],
  });
  fs.writeFileSync(spill.file, body, 'utf8');

  const mutableFs = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((file: fs.PathOrFileDescriptor, options?: unknown) => {
    if (String(file) === spill.file) {
      const error = new Error('mock EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (originalRead as (a: unknown, b?: unknown) => unknown)(file, options);
  }) as typeof fs.readFileSync;

  const tracker = makeTracker();
  tracker.matchSpill = spill;
  tracker.onMatch = () => {};
  try {
    tracker.replayPendingMatchSpill();
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  assert.ok(tracker.pendingMatchWritesVM()?.spillError, '读失败必须透出 spillError');
  assert.equal(fs.existsSync(spill.file), true, '读失败绝不能 unlink spill 文件');
  assert.equal(fs.readFileSync(spill.file, 'utf8'), body, '读失败绝不能覆盖 spill 文件');
  // 退出冲刷（内存队列仍为空）同样不得删除/覆盖
  tracker.dispose();
  assert.equal(fs.existsSync(spill.file), true, '退出冲刷也不得 unlink');
  assert.equal(fs.readFileSync(spill.file, 'utf8'), body, '退出冲刷也不得覆盖');
});

test('P1-1：全空写入不再隐式删除文件，而是留下空队列文件', (t) => {
  const spill = tmpSpill(t);
  assert.equal(spill.write([], []), undefined);
  assert.equal(fs.existsSync(spill.file), true, '「全空即删」的隐式副作用必须去掉');
  const onDisk = spill.read();
  assert.deepEqual(onDisk.pending, []);
  assert.deepEqual(onDisk.failed, []);
  assert.equal(onDisk.error, undefined, '空队列文件不得被判成损坏');
});
