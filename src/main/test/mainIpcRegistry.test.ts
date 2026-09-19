/**
 * Electron 耦合层的行为测试（P2-5 第一批）：mainIpc.ts 的 sender ACL 与入参校验器注册面。
 *
 * 此前这一层只有源码正则锁（mainContext.test.ts 读 main.ts 断言 /const appCtx = createAppContext\(\)/、
 * ipcSchema.test.ts 扫描通道枚举），注册面本身一次都没被执行过：把 handler 里的校验器调用整段删掉、
 * 或把 ACL 判定写反，正则锁照样全绿。
 *
 * 做法：往 require.cache 里塞一个最小 electron 假模块。mainIpc.ts 的运行时依赖只有
 * `ipcMain.handle` / `ipcMain.on`（BrowserWindow / IpcMainEvent / WebContents 都是 type-only
 * import，编译后不留运行时引用），所以假模块只需实现这两个方法即可捕获注册进去的 handler，
 * 之后直接以假 event 调用它们，断言真实行为。不需要改任何生产代码。
 *
 * node --test 默认按文件进程隔离，本文件对 require.cache 的改写不会外溢到其它测试文件。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type { BrowserWindow } from 'electron';

type Registered = (event: unknown, ...args: unknown[]) => unknown;

const handlers = new Map<string, Registered>();
const listeners = new Map<string, Registered>();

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
    ipcMain: {
      handle: (channel: string, fn: Registered) => handlers.set(channel, fn),
      on: (channel: string, fn: Registered) => listeners.set(channel, fn),
    },
  },
} as unknown as NodeModule;

const mainIpc = req('../mainIpc') as typeof import('../mainIpc');

/** 假窗口：只提供 registerIpcSenderRole 用到的 webContents.id 与 once('destroyed') */
function fakeWindow(id: number) {
  const onDestroyed: (() => void)[] = [];
  const win = {
    webContents: {
      id,
      once: (event: string, cb: () => void) => {
        if (event === 'destroyed') onDestroyed.push(cb);
      },
    },
  } as unknown as BrowserWindow;
  return {
    win,
    event: { sender: { id } },
    destroy: () => {
      for (const cb of onDestroyed.splice(0)) cb();
    },
  };
}

/** 拒绝路径会 console.warn，屏蔽掉以免 reporter 输出里混入看似失败的日志 */
function quiet<T>(fn: () => T): T {
  const original = console.warn;
  console.warn = () => {};
  try {
    return fn();
  } finally {
    console.warn = original;
  }
}

const FORBIDDEN = { ok: false, error: 'forbidden' };

test('handleIpc：未登记角色的 sender 被拒（fail-close），handler 一次都不执行', () => {
  const seen: unknown[][] = [];
  mainIpc.handleIpc('get-state', (_e, ...args: unknown[]) => {
    seen.push(args);
    return { ok: true };
  });
  const invoke = handlers.get('get-state')!;
  assert.ok(invoke, 'handleIpc 必须真的注册到 ipcMain.handle');
  // 'get-state' 对三种角色都开放，但这个 webContents 从未 registerIpcSenderRole
  assert.deepEqual(
    quiet(() => invoke({ sender: { id: 9001 } })),
    FORBIDDEN,
  );
  assert.deepEqual(seen, [], '未授权时 handler 不得被调用');
});

test('handleIpc：登记角色后放行，且策略表里的 validators 真的作用在入参上', () => {
  const w = fakeWindow(9002);
  mainIpc.registerIpcSenderRole(w.win, 'main');

  const langs: unknown[] = [];
  mainIpc.handleIpc('set-lang', (_e, lang: unknown) => {
    langs.push(lang);
    return { ok: true };
  });
  const setLang = handlers.get('set-lang')!;
  setLang(w.event, 'en-US');
  // normalizeLang 把非法值收敛成默认语言——handler 拿到的必须是校验后的值
  setLang(w.event, { toString: () => 'zh-CN' });
  setLang(w.event, 'de-DE');
  assert.deepEqual(langs, ['en-US', 'zh-CN', 'zh-CN']);

  // 多校验器按位置对应；实参少于登记数量时缺省位按 undefined 过校验器
  const details: unknown[][] = [];
  mainIpc.handleIpc('get-card-details', (_e, ...args: unknown[]) => {
    details.push(args);
    return null;
  });
  const getCard = handlers.get('get-card-details')!;
  getCard(w.event, '  EX1_001  ', 2);
  getCard(w.event, { evil: true }, 99);
  getCard(w.event, 'EX1_002');
  assert.deepEqual(details, [
    ['EX1_001', 2], // parseCardId 去空白、parsePremium 放行 1/2/3
    ['', undefined], // 非字符串 → ''；非法品质 → undefined
    ['EX1_002', undefined],
  ]);
});

test('handleIpc：角色白名单按通道生效——overlay 拿不到主窗专属的特权通道', () => {
  const overlay = fakeWindow(9003);
  const main = fakeWindow(9004);
  mainIpc.registerIpcSenderRole(overlay.win, 'overlay');
  mainIpc.registerIpcSenderRole(main.win, 'main');

  let cleared = 0;
  mainIpc.handleIpc('clear-matches', () => {
    cleared++;
    return { ok: true };
  });
  const clearMatches = handlers.get('clear-matches')!;
  assert.deepEqual(
    quiet(() => clearMatches(overlay.event)),
    FORBIDDEN,
  );
  assert.equal(cleared, 0, '悬浮层不得触发清除全部战绩');
  assert.deepEqual(clearMatches(main.event), { ok: true });
  assert.equal(cleared, 1);

  // 悬浮层内切换卡组（docs/12 §4.3）：只读列表与换卡组两条对悬浮层开放，
  // 但卡组库的**写**操作仍只对主窗开放——开放的是「谁能发」，不是整个卡组库 CRUD
  let listed = 0;
  mainIpc.handleIpc('deck-lib-list', () => {
    listed++;
    return [];
  });
  const deckLibList = handlers.get('deck-lib-list')!;
  assert.deepEqual(deckLibList(overlay.event), []);
  assert.deepEqual(deckLibList(main.event), []);
  assert.equal(listed, 2);
  let imported = 0;
  mainIpc.handleIpc('import-deck', () => {
    imported++;
    return { ok: true, error: null };
  });
  const importDeck = handlers.get('import-deck')!;
  assert.deepEqual(importDeck(overlay.event, 'AAECAQ=='), { ok: true, error: null });
  assert.equal(imported, 1, '悬浮层必须能换上一副卡组');
  let saved = 0;
  mainIpc.handleIpc('deck-lib-save', () => {
    saved++;
    return { ok: true };
  });
  const deckLibSave = handlers.get('deck-lib-save')!;
  assert.deepEqual(
    quiet(() => deckLibSave(overlay.event, { name: 'x', code: 'y' })),
    FORBIDDEN,
  );
  assert.equal(saved, 0, '悬浮层不得写卡组库');

  // 反向：悬浮层专属通道对主窗关闭（OVERLAY_WINDOWS 白名单不含 main）
  let toggled = 0;
  mainIpc.handleIpc('toggle-secret', () => {
    toggled++;
    return { ok: true };
  });
  const toggleSecret = handlers.get('toggle-secret')!;
  assert.deepEqual(
    quiet(() => toggleSecret(main.event, 'EX1_001')),
    FORBIDDEN,
  );
  assert.equal(toggled, 0);
  assert.deepEqual(toggleSecret(overlay.event, 'EX1_001'), { ok: true });
  assert.equal(toggled, 1);
});

test('onIpc：未授权事件直接丢弃（无返回值可透出），授权后 listener 收到校验后的入参', () => {
  const w = fakeWindow(9005);
  const ready: unknown[][] = [];
  mainIpc.onIpc('renderer-ready', (_e, ...args: unknown[]) => {
    ready.push(args);
  });
  const rendererReady = listeners.get('renderer-ready')!;
  assert.ok(rendererReady, 'onIpc 必须真的注册到 ipcMain.on');
  assert.equal(rendererReady({ sender: { id: 9005 } }), undefined);
  assert.deepEqual(ready, [], '未登记角色的 on 事件必须被丢弃');
  mainIpc.registerIpcSenderRole(w.win, 'main');
  rendererReady(w.event);
  assert.equal(ready.length, 1);
});

test('registerIpcSenderRole：webContents 销毁后角色注销，同 id 的后续调用回到 fail-close', () => {
  const w = fakeWindow(9006);
  mainIpc.registerIpcSenderRole(w.win, 'main');
  assert.equal(mainIpc.ipcSenderRole(w.event as { sender: never }), 'main');

  const getState = handlers.get('get-state')!;
  assert.deepEqual(getState(w.event), { ok: true });

  w.destroy();
  assert.equal(mainIpc.ipcSenderRole(w.event as { sender: never }), undefined);
  // 销毁后同一个 id 被新窗口复用时不得继承旧角色
  assert.deepEqual(
    quiet(() => getState(w.event)),
    FORBIDDEN,
  );
});
