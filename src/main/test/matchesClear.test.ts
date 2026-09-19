import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  afterMatchesCleared,
  attachClearDiagnostics,
  backupMatchesBeforeClear,
  clearMatchesBackupPaths,
  clearMatchesConfirmed,
  clearMatchesDialogOpts,
  runClearMatches,
  runClearMatchesAfterFlush,
} from '../matchesClear';

const realIo = {
  exists: (p: string) => fs.existsSync(p),
  copy: (src: string, dest: string) => fs.copyFileSync(src, dest, fs.constants.COPYFILE_EXCL),
};

function tmp(t: { after(fn: () => void): void }): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-clear-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test('clearMatchesDialogOpts：默认焦点与 Esc 都是取消，只有第 0 个按钮算确认', () => {
  const opts = clearMatchesDialogOpts((k, f) => `${k}|${f}`);
  assert.equal(opts.type, 'warning');
  assert.equal(opts.buttons.length, 2);
  assert.equal(opts.defaultId, 1);
  assert.equal(opts.cancelId, 1);
  assert.match(opts.buttons[0]!, /dialog\.clearMatches\.confirm/);
  assert.match(opts.detail, /pre-clear/);
  assert.equal(clearMatchesConfirmed(0, opts), true);
  assert.equal(clearMatchesConfirmed(1, opts), false);
  assert.equal(clearMatchesConfirmed(-1, opts), false);
});

test('clearMatchesBackupPaths：与 matches.json 同目录，WAL 同名加 .wal', () => {
  const p = clearMatchesBackupPaths(path.join('U', 'matches.json'), 1700000000000);
  assert.equal(p.json, path.join('U', 'matches.pre-clear-1700000000000.json'));
  assert.equal(p.wal, path.join('U', 'matches.pre-clear-1700000000000.json.wal'));
});

test('backupMatchesBeforeClear：主文件与 WAL 各自存在才复制；从未有战绩时无备份也不算失败', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  assert.deepEqual(backupMatchesBeforeClear(file, 1, realIo), {
    backupPath: undefined,
    copied: [],
  });
  fs.writeFileSync(file, '[{"ts":1}]');
  fs.writeFileSync(`${file}.wal`, '{"ts":2}\n');
  const r = backupMatchesBeforeClear(file, 2, realIo);
  assert.equal(r.copied.length, 2);
  assert.equal(r.backupPath, path.join(dir, 'matches.pre-clear-2.json'));
  assert.equal(fs.readFileSync(r.backupPath!, 'utf8'), '[{"ts":1}]');
  assert.equal(fs.readFileSync(`${r.backupPath}.wal`, 'utf8'), '{"ts":2}\n');
});

test('runClearMatches：备份先于清空；备份失败即放弃且不碰 store（§3.1）', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1}]');
  const calls: string[] = [];
  const r = runClearMatches({
    matchesFile: file,
    nowMs: 5,
    io: {
      exists: realIo.exists,
      copy: () => {
        calls.push('copy');
        throw new Error('EACCES');
      },
    },
    clearAll: () => {
      calls.push('clearAll');
      return 1;
    },
    onCleared: () => calls.push('onCleared'),
  });
  assert.deepEqual(r, { ok: false, cleared: 0, error: 'backup' });
  assert.deepEqual(calls, ['copy'], '备份失败后不得调用 clearAll / onCleared');
  assert.equal(fs.readFileSync(file, 'utf8'), '[{"ts":1}]');
});

test('runClearMatches：成功路径返回条数与备份路径，并触发 onCleared', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1},{"ts":2}]');
  let cleared = 0;
  const r = runClearMatches({
    matchesFile: file,
    nowMs: 7,
    io: realIo,
    clearAll: () => 2,
    onCleared: () => {
      cleared++;
    },
  });
  assert.deepEqual(r, {
    ok: true,
    cleared: 2,
    backupPath: path.join(dir, 'matches.pre-clear-7.json'),
    backups: [path.join(dir, 'matches.pre-clear-7.json')],
  });
  assert.equal(cleared, 1);
  assert.equal(fs.existsSync(path.join(dir, 'matches.pre-clear-7.json')), true);
});

test('runClearMatches：clearAll 抛错 → write 失败但备份路径仍回传，不触发 onCleared', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1}]');
  let onCleared = 0;
  const r = runClearMatches({
    matchesFile: file,
    nowMs: 9,
    io: realIo,
    clearAll: () => {
      throw new Error('disk full');
    },
    onCleared: () => {
      onCleared++;
    },
  });
  assert.deepEqual(r, {
    ok: false,
    cleared: 0,
    error: 'write',
    backupPath: path.join(dir, 'matches.pre-clear-9.json'),
    backups: [path.join(dir, 'matches.pre-clear-9.json')],
  });
  assert.equal(onCleared, 0);
});

test('X-04 afterMatchesCleared：先丢弃内存挂起队列，再抬 revision / 清缓存，最后广播', () => {
  const calls: string[] = [];
  afterMatchesCleared({
    discardPendingMatchWrites: () => calls.push('discard'),
    bumpRevisions: () => calls.push('bump'),
    clearRematchCache: () => calls.push('rematch'),
    broadcast: () => calls.push('broadcast'),
  });
  assert.deepEqual(calls, ['discard', 'bump', 'rematch', 'broadcast']);
});

test('X-04 runClearMatches：clearAll 抛错时 onCleared 不触发，内存挂起队列必须原样保留', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1}]');
  const pending = [{ sourceKey: 'a' }, { sourceKey: 'b' }];
  const calls: string[] = [];
  const r = runClearMatches({
    matchesFile: file,
    nowMs: 11,
    io: realIo,
    clearAll: () => {
      calls.push('clearAll');
      throw new Error('EPERM');
    },
    onCleared: () =>
      afterMatchesCleared({
        discardPendingMatchWrites: () => {
          calls.push('discard');
          pending.length = 0;
        },
        bumpRevisions: () => calls.push('bump'),
        clearRematchCache: () => calls.push('rematch'),
        broadcast: () => calls.push('broadcast'),
      }),
  });
  assert.ok(!r.ok && r.error === 'write');
  assert.deepEqual(calls, ['clearAll'], 'clearAll 失败后不得丢弃队列、不得广播');
  assert.equal(pending.length, 2, '内存挂起队列保持不动');
});

test('attachClearDiagnostics：失败结果带上步骤与全部备份路径', () => {
  const out = attachClearDiagnostics(
    { ok: false, cleared: 0, error: 'write', backupPath: 'a.json' },
    { steps: ['archive-clear', 'snapshot'], backups: ['a.json', 'b.jsonl'], detail: 'EPERM' },
  );
  assert.deepEqual(out.steps, ['archive-clear', 'snapshot']);
  assert.deepEqual(out.backups, ['a.json', 'b.jsonl']);
  assert.equal(out.detail, 'EPERM');
});

test('R03：spillError 或冲刷抛错阻断清除；纯 quality 失败不阻断', (t) => {
  const dir = tmp(t);
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1}]');
  const calls: string[] = [];
  const run = () =>
    runClearMatches({
      matchesFile: file,
      nowMs: 13,
      io: realIo,
      clearAll: () => {
        calls.push('clearAll');
        return 1;
      },
      onCleared: () => {
        calls.push('discard');
      },
    });

  const spill = runClearMatchesAfterFlush({
    flush: () => ({ ok: false, spillError: 'injected', qualityOk: true }),
    runClear: run,
  });
  assert.deepEqual(spill, { ok: false, cleared: 0, error: 'flush', detail: 'injected' });
  assert.deepEqual(calls, []);

  const threw = runClearMatchesAfterFlush({
    flush: () => {
      throw new Error('flush boom');
    },
    runClear: run,
  });
  assert.equal(threw.ok, false);
  if (!threw.ok) assert.equal(threw.error, 'flush');
  assert.deepEqual(calls, []);

  const qualityOnly = runClearMatchesAfterFlush({
    flush: () => ({ ok: false, qualityOk: false }),
    runClear: run,
  });
  assert.equal(qualityOnly.ok, true);
  assert.deepEqual(calls, ['clearAll', 'discard']);
});

test('attachClearDiagnostics：合并 result.backups 与 extra.backups', () => {
  const out = attachClearDiagnostics(
    {
      ok: true,
      cleared: 1,
      backupPath: 'matches.pre-clear-1.json',
      backups: ['matches.pre-clear-1.json', 'matches.pre-clear-1.json.wal'],
    },
    { backups: ['matches.archive.pre-clear-1.jsonl', 'pending-matches.pre-clear-1.json'] },
  );
  assert.deepEqual(out.backups, [
    'matches.pre-clear-1.json',
    'matches.pre-clear-1.json.wal',
    'matches.archive.pre-clear-1.jsonl',
    'pending-matches.pre-clear-1.json',
  ]);
});
