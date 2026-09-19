/**
 * M5（安装目录解析的缓存节奏 + product.db 异步）与 M6（设置合并写 + fsync 取舍）的行为测试。
 *
 * 这两项都是「每隔几秒在主线程上做一件重活」型的问题：M5 是每 5 s 同步扫 125 条候选
 * 并整读数 MB 的 product.db；M6 是每次拖动面板都同步写盘 + 3 次 fsync。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  HS_DIR_HIT_TTL_MS,
  HS_DIR_MISS_BASE_TTL_MS,
  HS_DIR_MISS_MAX_TTL_MS,
  detectHsInstallDirsAsync,
  hsDirCacheFresh,
  hsDirCacheTtlMs,
} from '../hsPath';
import { SETTINGS_WRITE_DEBOUNCE_MS, SettingsStore, defaultSettings } from '../settings';
import { settingsPatchIsGeometryOnly } from '../settingsSchema';
import { writeFileAtomic } from '../fsSafe';

/* ─────────────────────────── M5 ─────────────────────────── */

test('M5：命中给长缓存，未命中按 2 的幂退避并封顶', () => {
  assert.equal(hsDirCacheTtlMs(true, 0), HS_DIR_HIT_TTL_MS);
  assert.equal(hsDirCacheTtlMs(true, 7), HS_DIR_HIT_TTL_MS, '命中后不再受连败次数影响');
  assert.equal(hsDirCacheTtlMs(false, 1), HS_DIR_MISS_BASE_TTL_MS, '第一次未命中按基数');
  assert.equal(hsDirCacheTtlMs(false, 2), HS_DIR_MISS_BASE_TTL_MS * 2);
  assert.equal(hsDirCacheTtlMs(false, 3), HS_DIR_MISS_BASE_TTL_MS * 4);
  assert.equal(hsDirCacheTtlMs(false, 99), HS_DIR_MISS_MAX_TTL_MS, '封顶');
  assert.ok(Number.isFinite(hsDirCacheTtlMs(false, 1e9)), '大数不得溢出成 Infinity');
  // 没装炉石的机器：原实现 5s 一次，现在退避后至少 5 min 一次
  assert.ok(HS_DIR_MISS_MAX_TTL_MS / HS_DIR_MISS_BASE_TTL_MS >= 60);
});

test('M5：hsPath 改了就作废缓存，不受 TTL 约束', () => {
  const cache = { settingsPath: 'C:\\A', dir: 'C:\\A', at: 1000, missStreak: 0 };
  assert.equal(hsDirCacheFresh(cache, 'C:\\A', 1000 + HS_DIR_HIT_TTL_MS - 1), true);
  assert.equal(hsDirCacheFresh(cache, 'C:\\A', 1000 + HS_DIR_HIT_TTL_MS), false, 'TTL 到期');
  assert.equal(hsDirCacheFresh(cache, 'D:\\B', 1001), false, '用户改了安装目录');
  assert.equal(hsDirCacheFresh(null, 'C:\\A', 1), false);
  // 未命中项用的是退避 TTL 而不是长缓存
  const miss = { settingsPath: '', dir: '', at: 0, missStreak: 1 };
  assert.equal(hsDirCacheFresh(miss, '', HS_DIR_MISS_BASE_TTL_MS - 1), true);
  assert.equal(hsDirCacheFresh(miss, '', HS_DIR_MISS_BASE_TTL_MS), false);
});

test('M5：product.db 走异步读，失败退化成探测不到而不是抛出去', async () => {
  const seen: string[] = [];
  const dirs = await detectHsInstallDirsAsync((p) => {
    seen.push(p);
    return Promise.resolve(Buffer.from('junk D:/Games/Hearthstone junk', 'latin1'));
  }, 'C:\\ProgramData');
  assert.deepEqual(dirs, ['D:\\Games\\Hearthstone']);
  assert.equal(seen.length, 1);
  assert.match(seen[0], /Battle\.net/);

  await assert.doesNotReject(async () => {
    const empty = await detectHsInstallDirsAsync(() => Promise.reject(new Error('EACCES')));
    assert.deepEqual(empty, []);
  });
});

/* ─────────────────────────── M6 ─────────────────────────── */

test('M6：纯几何补丁才走合并写；混入任何其它键都必须同步落盘', () => {
  assert.equal(settingsPatchIsGeometryOnly({ overlayPosDeck: { x: 1, y: 2 } }), true);
  assert.equal(settingsPatchIsGeometryOnly({ overlaySizeOpp: { w: 1, h: 2 } }), true);
  assert.equal(
    settingsPatchIsGeometryOnly({ extraWinDeckBounds: { x: 1, y: 2, w: 3, h: 4 } }),
    true,
  );
  assert.equal(
    settingsPatchIsGeometryOnly({ overlayPosDeck: { x: 1, y: 2 }, overlayEnabled: false }),
    false,
    '混入开关就必须同步写——用户动作要立刻可见地成功或失败',
  );
  assert.equal(settingsPatchIsGeometryOnly({ obsPassword: 'x' }), false);
  assert.equal(settingsPatchIsGeometryOnly({}), false, '空补丁不走合并写');
});

function tmpSettings(): { dir: string; file: string } {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-set-'));
  return { dir, file: path.join(dir, 'settings.json') };
}

test('M6：setDeferred 只改内存并合并一次落盘；flush 立刻写出', async () => {
  const { dir, file } = tmpSettings();
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  // 一次拖动会打很多次：全部只落一次盘
  for (let i = 0; i < 20; i++) store.setDeferred({ overlayPosDeck: { x: i, y: i } });
  assert.deepEqual(store.all.overlayPosDeck, { x: 19, y: 19 }, '内存立刻可见');

  store.flush();
  const onDisk = JSON.parse(fs.readFileSync(file, 'utf8')) as { overlayPosDeck: unknown };
  assert.deepEqual(onDisk.overlayPosDeck, { x: 19, y: 19 }, 'flush 后磁盘是合并后的最终值');

  // flush 之后没有待写项：再 flush 不应改变文件内容
  const before = fs.readFileSync(file, 'utf8');
  store.flush();
  assert.equal(fs.readFileSync(file, 'utf8'), before);
  fs.rmSync(dir, { recursive: true, force: true });
  assert.ok(SETTINGS_WRITE_DEBOUNCE_MS > 0);
});

test('M6：待写的几何值不会被随后的同步 set() 覆盖掉', () => {
  const { dir, file } = tmpSettings();
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  store.setDeferred({ overlayPosDeck: { x: 42, y: 24 } });
  store.set({ overlayEnabled: false });
  const onDisk = JSON.parse(fs.readFileSync(file, 'utf8')) as {
    overlayPosDeck: unknown;
    overlayEnabled: boolean;
  };
  assert.deepEqual(onDisk.overlayPosDeck, { x: 42, y: 24 }, '同步写必须带上待写的几何值');
  assert.equal(onDisk.overlayEnabled, false);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('M6：显式 set() 落盘失败仍然抛错并回滚（合并写不得削弱这条契约）', () => {
  const { dir, file } = tmpSettings();
  const store = new SettingsStore(file, defaultSettings('zh-CN'));
  store.setDeferred({ overlayPosDeck: { x: 7, y: 7 } });
  // 把目标变成目录，rename 必失败
  fs.rmSync(file, { force: true });
  fs.mkdirSync(file, { recursive: true });
  assert.throws(() => store.set({ overlayEnabled: false }));
  assert.equal(store.all.overlayEnabled, true, '内存必须回滚');
  fs.rmSync(dir, { recursive: true, force: true });
});

test('M6：fsync 可关闭，但 rename 的原子性不变（绝不留半截文件）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-atomic-'));
  const file = path.join(dir, 'a.json');
  writeFileAtomic(file, '{"v":1}', { fsync: false });
  assert.equal(fs.readFileSync(file, 'utf8'), '{"v":1}');
  writeFileAtomic(file, '{"v":2}', { fsync: false });
  assert.equal(fs.readFileSync(file, 'utf8'), '{"v":2}', '覆盖写仍然整份替换');
  // 不留 .tmp 残留
  assert.deepEqual(
    fs.readdirSync(dir).filter((n) => n.endsWith('.tmp')),
    [],
  );
  // 默认仍然 fsync（战绩 / 竞技场不改档位）
  writeFileAtomic(file, '{"v":3}');
  assert.equal(fs.readFileSync(file, 'utf8'), '{"v":3}');
  fs.rmSync(dir, { recursive: true, force: true });
});
