/**
 * 结构项的行为测试：host 初始化守卫、竞技场重投接线去重。
 *
 * 守卫这一条以前是「反正不会发生」的假设：boot 顺序一旦写反，报的是
 * 「Cannot read properties of undefined (reading 'ctx')」，离真正的原因十万八千里。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { retryPendingArenaDecksFor } from '../arenaDeckSync';
import type { ArenaStore } from '../arenaStore';

const req = createRequire(__filename);
const ELECTRON_ENTRY = req.resolve('electron');
req.cache[ELECTRON_ENTRY] = {
  id: ELECTRON_ENTRY,
  filename: ELECTRON_ENTRY,
  path: path.dirname(ELECTRON_ENTRY),
  loaded: true,
  children: [],
  paths: [],
  exports: {
    app: { isPackaged: false, getPath: () => '/tmp', getLocale: () => 'zh-CN' },
    clipboard: { readText: () => '' },
    globalShortcut: { register: () => true, unregisterAll: () => undefined },
    Menu: { buildFromTemplate: () => ({}) },
    nativeImage: { createFromDataURL: () => ({ isEmpty: () => false }), createEmpty: () => ({}) },
    Tray: class {},
    BrowserWindow: class {},
    dialog: {},
    screen: { getPrimaryDisplay: () => ({ workArea: { x: 0, y: 0, width: 1, height: 1 } }) },
    net: { fetch: () => Promise.reject(new Error('no net')) },
    safeStorage: { isEncryptionAvailable: () => false },
    session: { defaultSession: { setProxy: () => Promise.resolve() } },
  },
} as unknown as NodeModule;

test('初始化守卫：init* 之前调用导出函数，抛的是点名模块的错误而不是 undefined 属性读取', () => {
  const cases: { mod: string; call: () => unknown; expect: RegExp }[] = [
    {
      mod: '../mainShell',
      call: () => (req('../mainShell') as typeof import('../mainShell')).syncTray(),
      expect: /mainShell: initMainShell not called/,
    },
    {
      mod: '../mainCloud',
      call: () => (req('../mainCloud') as typeof import('../mainCloud')).stopCloudStats(),
      expect: /mainCloud: initMainCloud not called/,
    },
    {
      mod: '../mainIntegrations',
      call: () =>
        (req('../mainIntegrations') as typeof import('../mainIntegrations')).syncMemoryReader(),
      expect: /mainIntegrations: initMainIntegrations not called/,
    },
  ];
  for (const c of cases) {
    delete req.cache[req.resolve(c.mod)];
    assert.throws(c.call, c.expect, c.mod);
    // 错误信息里必须点名「谁没初始化」，不能是 undefined 属性读取
    try {
      c.call();
    } catch (err) {
      assert.doesNotMatch(
        (err as Error).message,
        /Cannot read propert/,
        `${c.mod} 仍在报 undefined 属性读取`,
      );
    }
  }
});

test('竞技场重投接线：四处调用共用一份 ctx→opts 映射，rarityOf 不会被漏传', () => {
  const applied: { slots: unknown; rarity: boolean }[] = [];
  const store = {
    setRarityOf: () => {
      applied.push({ slots: null, rarity: true });
    },
    clampAllPicks: () => false,
    // flushPendingArenaQueueCodes 需要的最小面
    current: () => undefined,
    applyQueuedDeckCode: () => false,
  } as unknown as ArenaStore;

  const changed = retryPendingArenaDecksFor({
    arenaStore: store,
    cardsDb: {
      getByDbf: (dbf: number) => ({ id: `CARD_${dbf}` }),
      get: () => ({ rarity: 'LEGENDARY' }),
    },
    arenaQueueDeckCodes: new Map(),
  });
  assert.equal(typeof changed, 'boolean');
  assert.equal(applied.length, 1, 'rarityOf 必须被接上——四处接线里最容易漏的就是它');
});
