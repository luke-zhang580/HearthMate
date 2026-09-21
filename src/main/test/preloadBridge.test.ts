/**
 * Electron 耦合层的行为测试（P2-5 第一批）：preload.ts / preload-overlay.ts 的桥接逻辑。
 *
 * 此前这两个文件只有源码正则锁：mainContext.test.ts:127 断言源码里出现 `cb(withI18n(s))`，
 * ipcSchema.test.ts:372 用正则数通道名。也就是说 i18n 合并、seq 单调去旧、unsubscribe、
 * 以及悬浮层 setSetting 的键白名单（最小权限的第一道纵深）从未被执行过一次——
 * 把 withI18n 换成恒等函数、或把 startsWith('overlayPos') 写反，正则锁全绿。
 *
 * 做法同 mainIpcRegistry.test.ts：塞一个最小 electron 假模块。两个 preload 都在模块加载时
 * 就跑完全部注册（ipcRenderer.on + contextBridge.exposeInMainWorld），所以只要在 require 前
 * 换掉假模块、并清掉被测模块的 require.cache，就能拿到一份全新的、彼此隔离的桥接实例。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';

type Listener = (event: unknown, ...args: unknown[]) => void;

interface FakeBridge {
  /** contextBridge.exposeInMainWorld 收到的对象 */
  api: Record<string, (...args: never[]) => unknown>;
  /** ipcRenderer.on 当前注册的监听器（removeListener 会真的摘掉） */
  listeners: Map<string, Listener[]>;
  invokes: { channel: string; args: unknown[] }[];
  sends: { channel: string; args: unknown[] }[];
  /** 下一次 ipcRenderer.invoke 的返回值 */
  invokeResult: unknown;
  emit(channel: string, payload: unknown): void;
}

const req = createRequire(__filename);
const ELECTRON_ENTRY = req.resolve('electron');
req.cache[ELECTRON_ENTRY] = {
  id: ELECTRON_ENTRY,
  filename: ELECTRON_ENTRY,
  path: path.dirname(ELECTRON_ENTRY),
  loaded: true,
  children: [],
  paths: [],
  exports: {},
} as unknown as NodeModule;

/** 换上新假模块、清掉 preload 的 cache 后重新加载，得到一份独立的桥接实例 */
function loadPreload(relative: '../preload' | '../preload-overlay'): FakeBridge {
  const listeners = new Map<string, Listener[]>();
  const bridge: FakeBridge = {
    api: {},
    listeners,
    invokes: [],
    sends: [],
    invokeResult: undefined,
    emit(channel, payload) {
      for (const fn of [...(listeners.get(channel) ?? [])]) fn({}, payload);
    },
  };
  req.cache[ELECTRON_ENTRY]!.exports = {
    contextBridge: {
      exposeInMainWorld: (key: string, value: Record<string, (...args: never[]) => unknown>) => {
        assert.equal(key, 'api', 'preload 只应暴露 window.api 一个键');
        bridge.api = value;
      },
    },
    ipcRenderer: {
      on: (channel: string, fn: Listener) => {
        listeners.set(channel, [...(listeners.get(channel) ?? []), fn]);
      },
      removeListener: (channel: string, fn: Listener) => {
        listeners.set(
          channel,
          (listeners.get(channel) ?? []).filter((f) => f !== fn),
        );
      },
      invoke: (channel: string, ...args: unknown[]) => {
        bridge.invokes.push({ channel, args });
        return Promise.resolve(bridge.invokeResult);
      },
      send: (channel: string, ...args: unknown[]) => {
        bridge.sends.push({ channel, args });
      },
    },
  };
  delete req.cache[req.resolve(relative)];
  req(relative);
  return bridge;
}

const call = <T>(bridge: FakeBridge, name: string, ...args: unknown[]): T =>
  (bridge.api[name] as (...a: unknown[]) => T)(...args);

for (const which of ['../preload', '../preload-overlay'] as const) {
  test(`${which}：i18n 字典经 'i18n' 通道缓存并合回每个交付的 state（M-04 契约）`, () => {
    const b = loadPreload(which);
    const seen: unknown[] = [];
    b.emit('i18n', { hello: '你好' });
    call<() => void>(b, 'onState', (s: unknown) => seen.push(s));
    // 每帧 state 不带字典，preload 负责合回去
    b.emit('state', { seq: 1, lang: 'zh-CN' });
    assert.deepEqual(seen, [{ seq: 1, lang: 'zh-CN', i18n: { hello: '你好' } }]);
    // 自带 i18n 的完整快照原样交付，不被缓存字典覆盖
    b.emit('state', { seq: 2, i18n: { hello: 'hi' } });
    assert.deepEqual(seen[1], { seq: 2, i18n: { hello: 'hi' } });
    // 且这份自带字典成为新的缓存
    b.emit('state', { seq: 3 });
    assert.deepEqual(seen[2], { seq: 3, i18n: { hello: 'hi' } });
  });

  test(`${which}：state 按 seq 单调交付，迟到的旧帧不回退渲染层`, () => {
    const b = loadPreload(which);
    const seen: number[] = [];
    call<() => void>(b, 'onState', (s: unknown) => seen.push((s as { seq: number }).seq));
    b.emit('state', { seq: 5 });
    b.emit('state', { seq: 3 });
    b.emit('state', { seq: 5 });
    b.emit('state', { seq: 6 });
    assert.deepEqual(seen, [5, 6], 'seq 不大于已交付值的帧必须被丢弃');
  });

  test(`${which}：onState 返回的 unsubscribe 真的摘掉监听（防重复订阅泄漏）`, () => {
    const b = loadPreload(which);
    const seen: number[] = [];
    const off = call<() => void>(b, 'onState', (s: unknown) =>
      seen.push((s as { seq: number }).seq),
    );
    b.emit('state', { seq: 1 });
    off();
    b.emit('state', { seq: 2 });
    assert.deepEqual(seen, [1]);
  });

  test(`${which}：getState 并入回放缓存——比推送更旧的 invoke 结果不得盖掉新帧`, async () => {
    const b = loadPreload(which);
    b.emit('state', { seq: 9, from: 'push' });
    b.invokeResult = { seq: 2, from: 'invoke' };
    const state = await call<Promise<unknown>>(b, 'getState');
    assert.deepEqual(
      b.invokes.map((i) => i.channel),
      ['get-state'],
    );
    assert.deepEqual(state, { seq: 9, from: 'push', i18n: {} });
  });

  test(`${which}：rendererReady 走 send 而不是 invoke（推送信号，无返回值）`, () => {
    const b = loadPreload(which);
    call<void>(b, 'rendererReady');
    assert.deepEqual(b.sends, [{ channel: 'renderer-ready', args: [] }]);
    assert.deepEqual(b.invokes, []);
  });
}

test('preload-overlay：setSetting 只放行 overlayPos* / overlaySize* 与三个就地键，其余在 preload 层丢弃', async () => {
  const b = loadPreload('../preload-overlay');
  await call<Promise<unknown>>(b, 'setSetting', {
    overlayPosX: 12,
    overlaySizeW: 340,
    // FINAL-SPEC §6.1 就地工具条的三个显式枚举键
    overlayOpacity: 0.7,
    overlayFontScale: 1.15,
    clickThroughLocked: true,
    // 白名单外：overlayScale 影响窗口几何，默认不放行（§11 开放项 INPANEL_SCALE）
    overlayScale: 1.3,
    obsPassword: 'secret',
    twitchOauth: 'oauth:xxx',
    memoryReaderEnabled: false,
    overlayLocked: true,
  });
  assert.deepEqual(b.invokes, [
    {
      channel: 'set-setting',
      args: [
        {
          overlayPosX: 12,
          overlaySizeW: 340,
          overlayOpacity: 0.7,
          overlayFontScale: 1.15,
          clickThroughLocked: true,
        },
      ],
    },
  ]);
});

test('preload-overlay：全部键都被过滤掉时不发 IPC，直接 resolve undefined', async () => {
  const b = loadPreload('../preload-overlay');
  const result = await call<Promise<unknown>>(b, 'setSetting', {
    obsPassword: 'secret',
    overlay: 1,
    posOverlayX: 1,
  });
  assert.equal(result, undefined);
  assert.deepEqual(b.invokes, [], '空补丁不得触发一次 set-setting');
});

test('preload-overlay：暴露面就是 overlay.ts 用到的 14 个成员，特权 API 不下发悬浮层', () => {
  const b = loadPreload('../preload-overlay');
  // 2026-09-19 增 deckLibList / importDeck（悬浮层内切换卡组，docs/12 §4.3）：
  // 前者只读、后者入参仍过主进程 parseDeckText，卡组库的写操作（save/update/delete）依旧不下发
  assert.deepEqual(Object.keys(b.api).sort(), [
    'deckLibList',
    'focusMain',
    'getCardDetails',
    'getState',
    'importDeck',
    'notifyMain',
    'onOverlayHotkey',
    'onState',
    'overlayHintShown',
    'overlaySetIgnore',
    'rendererReady',
    'setSetting',
    'simulateBgBattle',
    'toggleSecret',
  ]);
});

test('preload / preload-overlay：两侧暴露面按角色分家，特权 API 与悬浮层专属 API 互不越界', () => {
  const overlay = new Set(Object.keys(loadPreload('../preload-overlay').api));
  const main = new Set(Object.keys(loadPreload('../preload').api));
  // 两侧共有的基础面：状态订阅 + 就绪信号 + 设置写入 + 卡牌详情 + 悬浮层穿透
  for (const shared of [
    'getState',
    'onState',
    'rendererReady',
    'setSetting',
    'getCardDetails',
    'overlaySetIgnore',
  ]) {
    assert.ok(main.has(shared), `主窗口 preload 缺少 ${shared}`);
    assert.ok(overlay.has(shared), `悬浮层 preload 缺少 ${shared}`);
  }
  // 两侧都有的卡组面（悬浮层内切换卡组要用；importDeck 的入参仍由主进程校验）
  for (const deckShared of ['deckLibList', 'importDeck']) {
    assert.ok(main.has(deckShared), `主窗口 preload 缺少 ${deckShared}`);
    assert.ok(overlay.has(deckShared), `悬浮层 preload 缺少 ${deckShared}`);
  }
  // 主窗口独有的特权面（文件对话框 / 导出 / 备份 / 清除战绩 / 卡组库**写** / token）不下发悬浮层
  for (const privileged of [
    'exportMatchesCsv',
    'backupData',
    'clearMatches',
    'deckLibSave',
    'deckLibDelete',
    'rotateHttpOverlayToken',
    'openLogsDir',
    'openBackupsDir',
  ]) {
    assert.ok(main.has(privileged), `主窗口 preload 应有特权成员 ${privileged}`);
    assert.equal(overlay.has(privileged), false, `${privileged} 不得下发悬浮层`);
  }
  // 反向：悬浮层专属成员也不在主窗口（对应策略表里 roles 为 OVERLAY_WINDOWS 的五条通道）
  for (const overlayOnly of [
    'toggleSecret',
    'simulateBgBattle',
    'focusMain',
    'overlayHintShown',
    'notifyMain',
  ]) {
    assert.ok(overlay.has(overlayOnly), `悬浮层 preload 缺少 ${overlayOnly}`);
    assert.equal(main.has(overlayOnly), false, `${overlayOnly} 不应出现在主窗口 preload`);
  }
});

test('preload：setSetting 不做键过滤（主窗口是全量设置面，过滤在主进程侧）', async () => {
  const b = loadPreload('../preload');
  await call<Promise<unknown>>(b, 'setSetting', { obsPassword: 'secret', overlayPosX: 1 });
  assert.deepEqual(b.invokes, [
    { channel: 'set-setting', args: [{ obsPassword: 'secret', overlayPosX: 1 }] },
  ]);
});

test('preload：recheckLogConfig 走 recheck-log-config 通道（U4）', async () => {
  const b = loadPreload('../preload');
  await call<Promise<unknown>>(b, 'recheckLogConfig');
  assert.deepEqual(b.invokes, [{ channel: 'recheck-log-config', args: [] }]);
});

test('preload：exportMatchesCsv 原样转发筛选；无参调用不得凭空造一个空筛选（U3）', async () => {
  const b = loadPreload('../preload');
  await call<Promise<unknown>>(b, 'exportMatchesCsv', {
    filter: { gameType: 'GT_RANKED', result: 'WON' },
  });
  await call<Promise<unknown>>(b, 'exportMatchesCsv');
  assert.deepEqual(b.invokes, [
    { channel: 'export-matches-csv', args: [{ filter: { gameType: 'GT_RANKED', result: 'WON' } }] },
    // 无参调用要真的不带参：主进程据此走「全量导出」而不是「空筛选对象」
    { channel: 'export-matches-csv', args: [undefined] },
  ]);
});

test('preload：CSV / 回放导出显式转发保留真名选项，默认 false', async () => {
  const b = loadPreload('../preload');
  await call<Promise<unknown>>(b, 'exportMatchesCsv', { preserveRealNames: true });
  await call<Promise<unknown>>(b, 'exportMatchReplay', 'source:k');
  await call<Promise<unknown>>(b, 'exportMatchReplay', 'source:k', true);
  assert.deepEqual(b.invokes, [
    { channel: 'export-matches-csv', args: [{ preserveRealNames: true }] },
    {
      channel: 'export-match-replay',
      args: [{ key: 'source:k', preserveRealNames: false }],
    },
    {
      channel: 'export-match-replay',
      args: [{ key: 'source:k', preserveRealNames: true }],
    },
  ]);
});

test('preload：decodeDeck 走 decode-deck 通道并原样送文本（U7）', async () => {
  const b = loadPreload('../preload');
  await call<Promise<unknown>>(b, 'decodeDeck', 'AAECAQ==');
  assert.deepEqual(b.invokes, [{ channel: 'decode-deck', args: ['AAECAQ=='] }]);
});
