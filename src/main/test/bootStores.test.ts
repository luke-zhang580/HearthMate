import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { createAppContext } from '../mainContext';
import { ArenaStore } from '../arenaStore';
import { runDeferredStoreBoot, runDeferredStoreBootTasks } from '../mainBoot/bootStores';

function depsIn(dir: string) {
  return { userData: dir, appPath: dir, locale: 'zh-CN', resolveHsDir: () => '' };
}

test('runDeferredStoreBoot：不在当前调用栈内执行（先开窗再加载，D-06 / M-09 / A-14 调用侧）', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-boot-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const ctx = createAppContext();
  ctx.arenaStore = new ArenaStore(path.join(dir, 'arena.json'), {});
  let scheduled: (() => void) | null = null;
  let broadcasts = 0;
  runDeferredStoreBoot(
    ctx,
    depsIn(dir),
    () => {
      broadcasts++;
    },
    (fn) => {
      scheduled = fn;
    },
  );
  assert.equal(typeof scheduled, 'function', '任务必须交给调度器而不是同步执行');
  assert.equal(broadcasts, 0);
  // 退出中不再跑重任务
  ctx.isQuitting = true;
  scheduled!();
  assert.equal(broadcasts, 0);
});

test('runDeferredStoreBootTasks：本机无 Firestone、无炉石日志目录时两步都是 no-op，不抬版本不广播', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-boot-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const ctx = createAppContext();
  ctx.arenaStore = new ArenaStore(path.join(dir, 'arena.json'), {});
  ctx.firestonePack = { version: '0', extractedAt: 0, related: {}, groups: {} };
  let broadcasts = 0;
  const r = runDeferredStoreBootTasks(ctx, depsIn(dir), () => {
    broadcasts++;
  });
  assert.deepEqual(r, { firestoneUpdated: false, arenaRepaired: false });
  assert.equal(ctx.arenaRevision, 0);
  assert.equal(broadcasts, 0);
  assert.equal(fs.existsSync(path.join(dir, 'arena-repaired-v1')), false, '无日志目录不写修复标记');
});
