/**
 * Tauri 前端桥（`src/renderer/src/tauri/api.ts` + `src/renderer/src/shared/bridge.ts`）的行为测试。
 *
 * 口径与 preloadBridge.test.ts / stateShards.test.ts 完全对齐：同一组合并语义用例在两套桥上
 * 各跑一遍。Electron 桥红了是 preload 回归，Tauri 桥红了是 shim 回归，两边不共享实现、只共享契约。
 *
 * 伪造的是 `window.__TAURI__`（`withGlobalTauri: true` 注入的那一份）：
 * `core.invoke` 记账并按编排返回，`event.listen` 把回调挂进本地表供 `emit()` 触发，
 * `core.convertFileSrc` 按 Tauri 真实规则（scripts/core.js:13-20）产出两种平台形态。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { withDom, importRenderer } from './fixtures/dom';
import { IPC_CHANNEL_POLICY } from '../ipcSchema';
import { STATE_SHARD_CHANNEL, STATE_SHARD_KEYS } from '../stateShards';
import { OVERLAY_IGNORE_CLOSEST_SEL } from '../../shared/overlay';

/* ═══════════════ 伪 window.__TAURI__ ═══════════════ */

interface TauriEnvelope {
  event: string;
  id: number;
  payload: unknown;
}
type TauriListener = (e: TauriEnvelope) => void;

interface FakeTauri {
  core: {
    invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
    convertFileSrc(filePath: string, protocol?: string): string;
  };
  event: { listen(event: string, handler: TauriListener): Promise<() => void> };
}

interface FakeHost {
  tauri: FakeTauri;
  invokes: { cmd: string; args: Record<string, unknown> | undefined }[];
  /** 下一次 invoke 的返回值 */
  invokeResult: unknown;
  emit(event: string, payload: unknown): void;
  listenerCount(event: string): number;
}

/** @param os 'windows' 走 `http://<scheme>.localhost/` 形态，其余走 `<scheme>://localhost/` */
function fakeTauri(os: 'windows' | 'linux' = 'linux'): FakeHost {
  const listeners = new Map<string, TauriListener[]>();
  let nextId = 1;
  const host: FakeHost = {
    invokes: [],
    invokeResult: undefined,
    tauri: {
      core: {
        invoke: (cmd, args) => {
          host.invokes.push({ cmd, args });
          return Promise.resolve(host.invokeResult);
        },
        convertFileSrc: (filePath, protocol = 'asset') => {
          const p = encodeURIComponent(filePath);
          return os === 'windows'
            ? `http://${protocol}.localhost/${p}`
            : `${protocol}://localhost/${p}`;
        },
      },
      event: {
        listen: (event, handler) => {
          listeners.set(event, [...(listeners.get(event) ?? []), handler]);
          return Promise.resolve(() => {
            listeners.set(
              event,
              (listeners.get(event) ?? []).filter((f) => f !== handler),
            );
          });
        },
      },
    },
    emit(event, payload) {
      for (const fn of [...(listeners.get(event) ?? [])]) {
        fn({ event, id: nextId++, payload });
      }
    },
    listenerCount: (event) => (listeners.get(event) ?? []).length,
  };
  return host;
}

/** 微任务排空：listen 的 Promise.all 与 rendererReady 的 then 都只隔几个 tick */
const tick = async (n = 3): Promise<void> => {
  for (let i = 0; i < n; i += 1) await Promise.resolve();
};

const delay = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** 轮询等待条件成立（rAF / setTimeout 节流的上报） */
async function waitFor(cond: () => boolean, ms = 500): Promise<void> {
  const deadline = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > deadline) throw new Error('等待超时');
    await delay(5);
  }
}

/* ═══════════════ 被测模块加载 ═══════════════ */

interface TauriApiModule {
  ipcCommandName(channel: string): string;
  IPC_ARG_NAMES: Record<string, readonly string[]>;
  ipcArgs(channel: string, args: readonly unknown[]): Record<string, unknown>;
  OVERLAY_RECT_SEL: string;
  OVERLAY_RECT_MIN_INTERVAL_MS: number;
  createTauriMainApi(g: FakeTauri): Record<string, (...a: never[]) => unknown>;
  createTauriOverlayApi(g: FakeTauri): Record<string, (...a: never[]) => unknown>;
}

const loadApi = (): Promise<TauriApiModule> =>
  importRenderer<TauriApiModule>('tauri/api.js', { fresh: true });

const call = <T>(
  api: Record<string, (...a: never[]) => unknown>,
  name: string,
  ...args: unknown[]
): T => (api[name] as (...a: unknown[]) => T)(...args);

/* ═══════════════ 通道名 / 参数名映射 ═══════════════ */

test('命令名映射：55 条通道逐条登记，`-`→`_` 为单射，无一落空', async () => {
  const { ipcCommandName, IPC_ARG_NAMES } = await loadApi();
  const channels = Object.keys(IPC_CHANNEL_POLICY);
  assert.equal(channels.length, 55, 'IPC_CHANNEL_POLICY 的通道数变了，shim 的登记面要同步');
  assert.deepEqual(
    Object.keys(IPC_ARG_NAMES).sort(),
    [...channels].sort(),
    'shim 的 IPC_ARG_NAMES 必须与 IPC_CHANNEL_POLICY 键集完全一致（多一条是幽灵命令，少一条是运行期抛错）',
  );
  const commands = new Set<string>();
  for (const channel of channels) {
    const cmd = ipcCommandName(channel);
    assert.match(cmd, /^[a-z0-9_]+$/, `${channel} 映射出的命令名不是合法 Rust 函数名：${cmd}`);
    assert.equal(cmd, channel.replace(/-/g, '_'));
    assert.equal(commands.has(cmd), false, `命令名冲突：${cmd}`);
    commands.add(cmd);
  }
  assert.equal(commands.size, 55, '55 条通道必须映射到 55 个互不相同的命令');
});

test('位置参数 → 具名参数：按登记名装箱，undefined 整键省略', async () => {
  const { ipcArgs } = await loadApi();
  assert.deepEqual(ipcArgs('get-card-details', ['EX1_001', 2]), {
    cardId: 'EX1_001',
    premium: 2,
  });
  // preload 的「无参调用不得凭空造一个空筛选」在 Tauri 侧等价于整键省略（Rust 收到 None）
  assert.deepEqual(ipcArgs('export-matches-csv', [undefined]), {});
  assert.deepEqual(ipcArgs('get-card-details', ['EX1_001']), { cardId: 'EX1_001' });
  assert.deepEqual(ipcArgs('backup-data', []), {});
  assert.throws(() => ipcArgs('no-such-channel', []), /未登记的 IPC 通道/);
});

/* ═══════════════ 状态流合并（与 preloadBridge / stateShards 同题） ═══════════════ */

for (const which of ['main', 'overlay'] as const) {
  const build = async (host: FakeHost): Promise<Record<string, (...a: never[]) => unknown>> => {
    const mod = await loadApi();
    return which === 'main'
      ? mod.createTauriMainApi(host.tauri)
      : mod.createTauriOverlayApi(host.tauri);
  };

  test(`tauri/${which}：i18n 字典经 'i18n' 事件缓存并合回每个交付的 state（M-04 契约）`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const seen: unknown[] = [];
    host.emit('i18n', { hello: '你好' });
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s));
    host.emit('state', { seq: 1, lang: 'zh-CN' });
    assert.deepEqual(seen, [{ seq: 1, lang: 'zh-CN', i18n: { hello: '你好' } }]);
    host.emit('state', { seq: 2, i18n: { hello: 'hi' } });
    assert.deepEqual(seen[1], { seq: 2, i18n: { hello: 'hi' } });
    host.emit('state', { seq: 3 });
    assert.deepEqual(seen[2], { seq: 3, i18n: { hello: 'hi' } });
  });

  test(`tauri/${which}：state 按 seq 单调交付，迟到的旧帧不回退渲染层`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const seen: number[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push((s as { seq: number }).seq));
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 3 });
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 6 });
    assert.deepEqual(seen, [5, 6], 'seq 不大于已交付值的帧必须被丢弃');
  });

  test(`tauri/${which}：onState 返回的 unsubscribe 真的摘掉订阅（防重复订阅泄漏）`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const seen: number[] = [];
    const off = call<() => void>(api, 'onState', (s: unknown) =>
      seen.push((s as { seq: number }).seq),
    );
    host.emit('state', { seq: 1 });
    off();
    host.emit('state', { seq: 2 });
    assert.deepEqual(seen, [1]);
    // 底层 listen 只挂一次，不随订阅数增减（与 preload 的 per-subscription 监听器不同，行为等价）
    assert.equal(host.listenerCount('state'), 1);
  });

  test(`tauri/${which}：晚订阅立刻回放最新快照`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    host.emit('state', { seq: 7, lang: 'zh-CN' });
    const seen: unknown[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s));
    assert.deepEqual(seen, [{ seq: 7, lang: 'zh-CN', i18n: {} }]);
  });

  test(`tauri/${which}：getState 走 get_state 命令并入回放缓存——更旧的结果不得盖掉新帧`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    host.emit('state', { seq: 9, from: 'push' });
    host.invokeResult = { seq: 2, from: 'invoke' };
    const state = await call<Promise<unknown>>(api, 'getState');
    assert.deepEqual(host.invokes, [{ cmd: 'get_state', args: {} }]);
    assert.deepEqual(state, { seq: 9, from: 'push', i18n: {} });
  });

  test(`tauri/${which}：分片先到、热帧后到，渲染层拿到的仍是完整 AppState`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const SETTINGS = { overlayEnabled: true };
    const META = { CARD: { wr: 55 } };
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    host.emit(STATE_SHARD_CHANNEL, { settings: SETTINGS, metaStats: META, cloud: null });
    host.emit('state', { seq: 1, lang: 'zh-CN', game: { inGame: true } });
    assert.equal(seen.length, 1);
    assert.equal(seen[0].settings, SETTINGS, 'state.settings 的读取路径必须仍然可用');
    assert.equal(seen[0].metaStats, META);
    assert.equal(seen[0].cloud, null, 'null 分片也要合回去，不能变成 undefined');
    assert.deepEqual(seen[0].i18n, {});
  });

  test(`tauri/${which}：六片键表与 stateShards.STATE_SHARD_KEYS 逐条一致`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const delta: Record<string, unknown> = {};
    for (const k of STATE_SHARD_KEYS) delta[k] = `v:${k}`;
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    host.emit(STATE_SHARD_CHANNEL, delta);
    // 多送一个不在键表里的块：不得被 shim 收编（否则热帧会被灌进主进程没打算下发的字段）
    host.emit(STATE_SHARD_CHANNEL, { notAShard: 'x' });
    host.emit('state', { seq: 1 });
    for (const k of STATE_SHARD_KEYS) {
      assert.equal(seen[0][k], `v:${k}`, `分片 ${k} 没被合回热帧`);
    }
    assert.equal('notAShard' in seen[0], false, '非登记分片不得混进 AppState');
  });

  test(`tauri/${which}：get-state 的完整快照自带分片，不被旧缓存盖掉，并成为新缓存`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    host.emit(STATE_SHARD_CHANNEL, { settings: { overlayEnabled: true } });
    const own = { overlayEnabled: false };
    host.invokeResult = { seq: 10, settings: own, i18n: { a: 'b' } };
    const state = (await call<Promise<unknown>>(api, 'getState')) as Record<string, unknown>;
    assert.equal(state.settings, own, '完整快照自带的设置优先');
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    host.emit('state', { seq: 11 });
    assert.equal(seen.at(-1)?.settings, own, '完整快照里的分片要并入缓存');
  });

  test(`tauri/${which}：rendererReady 排在三条状态流订阅之后（Tauri 的 listen 是异步的）`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    call<void>(api, 'rendererReady');
    assert.deepEqual(host.invokes, [], 'listen 尚未全部 resolve 前不得发 renderer-ready');
    await tick();
    assert.deepEqual(host.invokes, [{ cmd: 'renderer_ready', args: {} }]);
    for (const channel of ['state', 'state-shard', 'i18n']) {
      assert.equal(host.listenerCount(channel), 1, `${channel} 必须在 renderer-ready 之前挂好`);
    }
  });
}

/* ═══════════════ 暴露面：与两份 preload 键集逐字相同 ═══════════════ */

type ElectronListener = (event: unknown, ...args: unknown[]) => void;

/** 与 preloadBridge.test 同款：塞一个最小 electron 假模块，拿到 preload 的真实暴露面 */
function preloadKeys(relative: '../preload' | '../preload-overlay'): string[] {
  const req = createRequire(__filename);
  const entry = req.resolve('electron');
  let exposed: Record<string, unknown> = {};
  req.cache[entry] = {
    id: entry,
    filename: entry,
    path: path.dirname(entry),
    loaded: true,
    children: [],
    paths: [],
    exports: {
      contextBridge: {
        exposeInMainWorld: (_k: string, v: Record<string, unknown>) => {
          exposed = v;
        },
      },
      ipcRenderer: {
        on: (_c: string, _f: ElectronListener) => undefined,
        removeListener: () => undefined,
        invoke: () => Promise.resolve(undefined),
        send: () => undefined,
      },
    },
  } as unknown as NodeModule;
  delete req.cache[req.resolve(relative)];
  req(relative);
  return Object.keys(exposed).sort();
}

test('暴露面：Tauri 主窗 shim 与 preload.ts 的 54 个成员逐字相同', async () => {
  const mod = await loadApi();
  const api = mod.createTauriMainApi(fakeTauri().tauri);
  const keys = Object.keys(api).sort();
  assert.equal(keys.length, 54);
  assert.deepEqual(keys, preloadKeys('../preload'), '两套桥的主窗暴露面必须一致');
});

test('暴露面：Tauri 悬浮层 shim 与 preload-overlay.ts 的 14 个成员逐字相同', async () => {
  const mod = await loadApi();
  const api = mod.createTauriOverlayApi(fakeTauri().tauri);
  const keys = Object.keys(api).sort();
  assert.equal(keys.length, 14);
  assert.deepEqual(keys, preloadKeys('../preload-overlay'), '两套桥的悬浮层暴露面必须一致');
  // 特权面不得下发悬浮层（与 preloadBridge.test 的反向断言同口径）
  for (const privileged of [
    'exportMatchesCsv',
    'backupData',
    'clearMatches',
    'deckLibSave',
    'openBackupsDir',
  ]) {
    assert.equal(keys.includes(privileged), false, `${privileged} 不得出现在悬浮层 shim`);
  }
});

/* ═══════════════ 逐条通道的调用形状 ═══════════════ */

test('主窗 shim：常用通道的命令名与具名参数', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriMainApi(host.tauri);
  await call<Promise<unknown>>(api, 'setLang', 'en-US');
  await call<Promise<unknown>>(api, 'setSetting', { obsPassword: 'secret', overlayPosX: 1 });
  await call<Promise<unknown>>(api, 'setArenaMode', 'run-1', 'underground');
  await call<Promise<unknown>>(api, 'setMatchNote', 'k', 'n');
  await call<Promise<unknown>>(api, 'getDeckStats', 'AAECAQ==', '快攻');
  await call<Promise<unknown>>(api, 'getCardDetails', 'EX1_001', 1);
  await call<Promise<unknown>>(api, 'exportMatchesCsv');
  await call<Promise<unknown>>(api, 'exportMatchReplay', 'source:k');
  await call<Promise<unknown>>(api, 'exportMatchReplay', 'source:k', true);
  await call<Promise<unknown>>(api, 'openBackupsDir');
  await call<Promise<unknown>>(api, 'decodeDeck', 'AAECAQ==');
  await call<Promise<unknown>>(api, 'recheckLogConfig');
  assert.deepEqual(host.invokes, [
    { cmd: 'set_lang', args: { lang: 'en-US' } },
    // 主窗不做键过滤（全量设置面，过滤在主进程侧），与 preload.ts 一致
    { cmd: 'set_setting', args: { patch: { obsPassword: 'secret', overlayPosX: 1 } } },
    { cmd: 'set_arena_mode', args: { payload: { runId: 'run-1', mode: 'underground' } } },
    { cmd: 'set_match_note', args: { payload: { key: 'k', note: 'n' } } },
    { cmd: 'get_deck_stats', args: { payload: { deckCode: 'AAECAQ==', deckName: '快攻' } } },
    { cmd: 'get_card_details', args: { cardId: 'EX1_001', premium: 1 } },
    { cmd: 'export_matches_csv', args: {} },
    {
      cmd: 'export_match_replay',
      args: { payload: { key: 'source:k', preserveRealNames: false } },
    },
    {
      cmd: 'export_match_replay',
      args: { payload: { key: 'source:k', preserveRealNames: true } },
    },
    { cmd: 'open_backups_dir', args: {} },
    { cmd: 'decode_deck', args: { text: 'AAECAQ==' } },
    { cmd: 'recheck_log_config', args: {} },
  ]);
});

test('主窗 shim：saveShareImage 的前缀 / 体积守卫与 preload.ts:156-162 同口径', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriMainApi(host.tauri);
  assert.deepEqual(
    await call<Promise<unknown>>(api, 'saveShareImage', 'data:image/jpeg;base64,x'),
    {
      ok: false,
      error: 'baddata',
    },
  );
  assert.deepEqual(host.invokes, [], '坏数据不得占一次 IPC');
  await call<Promise<unknown>>(api, 'saveShareImage', 'data:image/png;base64,AAAA');
  assert.deepEqual(host.invokes, [
    { cmd: 'save_share_image', args: { dataUrl: 'data:image/png;base64,AAAA' } },
  ]);
});

test('主窗 shim：onClipboardDeck / onFocusMain / onOverlayNotify 订阅与退订', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriMainApi(host.tauri);
  const codes: string[] = [];
  const off = call<() => void>(api, 'onClipboardDeck', (c: string) => codes.push(c));
  host.emit('clipboard-deck', 'AAECAQ==');
  host.emit('clipboard-deck', 42); // 非字符串帧丢弃
  off();
  host.emit('clipboard-deck', 'BBB');
  assert.deepEqual(codes, ['AAECAQ==']);

  const targets: unknown[] = [];
  call<() => void>(api, 'onFocusMain', (t: unknown) => targets.push(t));
  host.emit('focus-main', { tab: 'settings', anchor: 'overlay' });
  host.emit('focus-main', { anchor: 'x' }); // 缺 tab，丢弃
  assert.deepEqual(targets, [{ tab: 'settings', anchor: 'overlay' }]);

  const notices: unknown[] = [];
  call<() => void>(api, 'onOverlayNotify', (n: unknown) => notices.push(n));
  host.emit('overlay-notify', { kind: 'warn', key: 'overlay.locked' });
  host.emit('overlay-notify', { kind: 'warn' });
  assert.deepEqual(notices, [{ kind: 'warn', key: 'overlay.locked' }]);
});

test('悬浮层 shim：setSetting 只放行 overlayPos* / overlaySize* 与三个就地键', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriOverlayApi(host.tauri);
  await call<Promise<unknown>>(api, 'setSetting', {
    overlayPosX: 12,
    overlaySizeW: 340,
    overlayOpacity: 0.7,
    overlayFontScale: 1.15,
    clickThroughLocked: true,
    overlayScale: 1.3,
    obsPassword: 'secret',
    twitchOauth: 'oauth:xxx',
    memoryReaderEnabled: false,
    overlayLocked: true,
  });
  assert.deepEqual(host.invokes, [
    {
      cmd: 'set_setting',
      args: {
        patch: {
          overlayPosX: 12,
          overlaySizeW: 340,
          overlayOpacity: 0.7,
          overlayFontScale: 1.15,
          clickThroughLocked: true,
        },
      },
    },
  ]);
});

test('悬浮层 shim：全部键被过滤掉时不发 IPC，直接 resolve undefined', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriOverlayApi(host.tauri);
  const result = await call<Promise<unknown>>(api, 'setSetting', {
    obsPassword: 'secret',
    overlay: 1,
    posOverlayX: 1,
  });
  assert.equal(result, undefined);
  assert.deepEqual(host.invokes, [], '空补丁不得触发一次 set-setting');
});

test('悬浮层 shim：focusMain / notifyMain / toggleSecret / simulateBgBattle 的调用形状', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriOverlayApi(host.tauri);
  await call<Promise<unknown>>(api, 'focusMain', 'settings', 'overlay-row');
  await call<Promise<unknown>>(api, 'overlayHintShown');
  await call<Promise<unknown>>(api, 'notifyMain', 'warn', 'overlay.locked');
  await call<Promise<unknown>>(api, 'toggleSecret', 'EX1_001');
  await call<Promise<unknown>>(api, 'simulateBgBattle', { mine: [], opp: [] });
  assert.deepEqual(host.invokes, [
    { cmd: 'focus_main', args: { target: { tab: 'settings', anchor: 'overlay-row' } } },
    { cmd: 'overlay_hint_shown', args: {} },
    { cmd: 'overlay_notify', args: { notice: { kind: 'warn', key: 'overlay.locked' } } },
    { cmd: 'toggle_secret', args: { cardId: 'EX1_001' } },
    { cmd: 'simulate_bg_battle', args: { payload: { mine: [], opp: [] } } },
  ]);
});

test('悬浮层 shim：onOverlayHotkey 的载荷校验与 preload-overlay.ts:130-143 同口径', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriOverlayApi(host.tauri);
  const seen: unknown[] = [];
  call<() => void>(api, 'onOverlayHotkey', (p: unknown) => seen.push(p));
  host.emit('overlay-hotkey', { action: 'toggle-lock' });
  host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'deck' });
  host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'nope' });
  host.emit('overlay-hotkey', { action: 'toggle-panel' });
  host.emit('overlay-hotkey', { action: 'launch-missiles' });
  host.emit('overlay-hotkey', null);
  assert.deepEqual(seen, [{ action: 'toggle-lock' }, { action: 'toggle-panel', panel: 'deck' }]);
});

/* ═══════════════ 穿透上报：可交互矩形列表 ═══════════════ */

test('矩形上报：白名单选择器与 shared/overlay 的 OVERLAY_IGNORE_CLOSEST_SEL 逐字相同', async () => {
  const { OVERLAY_RECT_SEL } = await loadApi();
  assert.equal(
    OVERLAY_RECT_SEL,
    OVERLAY_IGNORE_CLOSEST_SEL,
    'shim 的取矩形选择器必须与 overlayFrame 的命中白名单同源',
  );
});

/** 给节点装一个固定的 getBoundingClientRect（happy-dom 没有布局引擎，默认全 0） */
function stubRect(el: unknown, r: { x: number; y: number; w: number; h: number }): void {
  (el as unknown as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => ({
    left: r.x,
    top: r.y,
    width: r.w,
    height: r.h,
    right: r.x + r.w,
    bottom: r.y + r.h,
    x: r.x,
    y: r.y,
  });
}

test('矩形上报：从白名单元素取矩形，零尺寸（隐藏）的不进列表', async () => {
  await withDom(
    '<div class="panel" id="a"></div><div class="panel hidden" id="b"></div><div id="c"></div>',
    async (ctx) => {
      const host = fakeTauri();
      const mod = await loadApi();
      const api = mod.createTauriOverlayApi(host.tauri);
      stubRect(ctx.byId('a'), { x: 10, y: 20, w: 300, h: 400 });
      stubRect(ctx.byId('b'), { x: 0, y: 0, w: 0, h: 0 });
      stubRect(ctx.byId('c'), { x: 0, y: 0, w: 99, h: 99 });
      call<Promise<void>>(api, 'overlaySetIgnore', false);
      await waitFor(() => host.invokes.length > 0);
      assert.deepEqual(host.invokes, [
        {
          cmd: 'overlay_set_ignore',
          args: { payload: { ignore: false, rects: [{ x: 10, y: 20, w: 300, h: 400 }] } },
        },
      ]);
    },
  );
});

test('矩形上报：集合不变不重发；ignore 或矩形任一变化才发（节流合并同一帧的多次调用）', async () => {
  await withDom('<div class="panel" id="a"></div>', async (ctx) => {
    const host = fakeTauri();
    const mod = await loadApi();
    const api = mod.createTauriOverlayApi(host.tauri);
    const a = ctx.byId('a');
    stubRect(a, { x: 0, y: 0, w: 100, h: 100 });

    // 同一帧内连打三次：节流合并成一次上报
    call<Promise<void>>(api, 'overlaySetIgnore', false);
    call<Promise<void>>(api, 'overlaySetIgnore', false);
    call<Promise<void>>(api, 'overlaySetIgnore', false);
    await waitFor(() => host.invokes.length > 0);
    await delay(60);
    assert.equal(host.invokes.length, 1, '同一帧的重复调用必须合并');

    // 值没变：不再发
    call<Promise<void>>(api, 'overlaySetIgnore', false);
    await delay(60);
    assert.equal(host.invokes.length, 1, '集合与 ignore 都没变就不该再发一次');

    // ignore 翻转：发
    call<Promise<void>>(api, 'overlaySetIgnore', true);
    await waitFor(() => host.invokes.length > 1);
    assert.equal((host.invokes[1]!.args!.payload as { ignore: boolean }).ignore, true);

    // 面板移动（ignore 没变）：靠 DOM 变化触发重采样，矩形变了就要发
    stubRect(a, { x: 40, y: 50, w: 100, h: 100 });
    a.setAttribute('style', 'left:40px');
    await waitFor(() => host.invokes.length > 2);
    assert.deepEqual((host.invokes[2]!.args!.payload as { rects: unknown[] }).rects, [
      { x: 40, y: 50, w: 100, h: 100 },
    ]);
  });
});

/* ═══════════════ shared/bridge.ts：选桥与两处 URL 注入点 ═══════════════ */

interface BridgeModule {
  isTauriHost(): boolean;
  initMainBridge(): Record<string, unknown>;
  initOverlayBridge(): Record<string, unknown>;
  hostBgImageCss(value: string): string;
}

interface CardArtModule {
  artScheme(): string;
  setArtScheme(origin: string): void;
  cardArtUrl(req: { cardId: string; kind: 'tile' | 'render' }): string;
}

/** 与 bridge.js 走同一个 URL，拿到同一份模块实例（注入是模块级状态） */
const loadCardArt = (): Promise<CardArtModule> =>
  import(
    pathToFileURL(path.resolve(__dirname, '../../shared/cardArt.js')).href
  ) as Promise<CardArtModule>;

test('bridge：Electron 宿主（无 window.__TAURI__）原样取 window.api，不改卡图前缀', async () => {
  await withDom('', async (ctx) => {
    const fakeApi = { getState: () => Promise.resolve({}) };
    (ctx.window as unknown as { api: unknown }).api = fakeApi;
    const bridge = await importRenderer<BridgeModule>('shared/bridge.js', { fresh: true });
    assert.equal(bridge.isTauriHost(), false);
    assert.equal(bridge.initMainBridge(), fakeApi);
    assert.equal(bridge.initOverlayBridge(), fakeApi);
    const cardArt = await loadCardArt();
    assert.equal(cardArt.artScheme(), 'card-art://');
    assert.equal(
      cardArt.cardArtUrl({ cardId: 'EX1_001', kind: 'tile' }),
      'card-art://tile/EX1_001.png',
    );
    // file:// 底图在 Electron 下原样
    assert.equal(
      bridge.hostBgImageCss('url("file:///home/u/bg.png")'),
      'url("file:///home/u/bg.png")',
    );
  });
});

test('bridge：Tauri/Linux 宿主注入 card-art://localhost/ 前缀，底图走 asset://localhost/', async () => {
  await withDom('', async (ctx) => {
    const host = fakeTauri('linux');
    (ctx.window as unknown as { __TAURI__: unknown }).__TAURI__ = host.tauri;
    const bridge = await importRenderer<BridgeModule>('shared/bridge.js', { fresh: true });
    const cardArt = await loadCardArt();
    try {
      assert.equal(bridge.isTauriHost(), true);
      assert.equal(cardArt.artScheme(), 'card-art://localhost/');
      assert.equal(
        cardArt.cardArtUrl({ cardId: 'EX1_001', kind: 'tile' }),
        'card-art://localhost/tile/EX1_001.png',
        '键整段落在 pathname 上，Rust 侧取 uri().path() 去掉前导 / 即缓存键',
      );
      assert.equal(
        bridge.hostBgImageCss('url("file:///home/u/my%20bg.png")'),
        `url("asset://localhost/${encodeURIComponent('/home/u/my bg.png')}")`,
        'convertFileSrc 收的是文件系统路径，不是 file URL',
      );
      assert.equal(bridge.hostBgImageCss('none'), 'none');
      assert.equal(
        bridge.hostBgImageCss('url("asset:texture-1.jpg")'),
        'url("asset:texture-1.jpg")',
      );
      assert.equal(
        bridge.hostBgImageCss('url("data:image/png;base64,AA")'),
        'url("data:image/png;base64,AA")',
      );
      // shim 被真正选上（暴露面是 54 / 14 个成员而不是 window.api）
      assert.equal(Object.keys(bridge.initMainBridge()).length, 54);
      assert.equal(Object.keys(bridge.initOverlayBridge()).length, 14);
    } finally {
      cardArt.setArtScheme(''); // 模块级状态，复位给同进程的后续用例
    }
  });
});

test('bridge：Tauri/Windows 宿主注入 http://card-art.localhost/ 前缀（WebView2 无自定义 scheme）', async () => {
  await withDom('', async (ctx) => {
    const host = fakeTauri('windows');
    (ctx.window as unknown as { __TAURI__: unknown }).__TAURI__ = host.tauri;
    await importRenderer<BridgeModule>('shared/bridge.js', { fresh: true });
    const cardArt = await loadCardArt();
    try {
      assert.equal(cardArt.artScheme(), 'http://card-art.localhost/');
      assert.equal(
        cardArt.cardArtUrl({ cardId: 'EX1_001', kind: 'tile' }),
        'http://card-art.localhost/tile/EX1_001.png',
      );
    } finally {
      cardArt.setArtScheme('');
    }
  });
});

/* ═══════════════ 资产装配：CSP 改写 ═══════════════ */

interface StageModule {
  tauriCsp(csp: string): string;
  stageHtml(html: string): string;
  publishStage(nextRoot: string, stageRoot: string): void;
  TAURI_CSP_ADDITIONS: Record<string, string[]>;
  STAGE_DIR: string;
}

const loadStage = (): Promise<StageModule> =>
  import(
    pathToFileURL(path.resolve(__dirname, '../../../scripts/stage-tauri-frontend.mjs')).href
  ) as Promise<StageModule>;

test('装配：CSP 追加 Tauri 来源，connect-src 缺省时以 default-src 为种子而不是凭空收紧', async () => {
  const { tauriCsp } = await loadStage();
  const out = tauriCsp(
    "default-src 'self'; img-src 'self' card-art: data: file:; script-src 'self'",
  );
  const byName = new Map(
    out
      .split(';')
      .map((p) => p.trim().split(/\s+/))
      .map(([name, ...tokens]) => [name, tokens]),
  );
  // IPC：invoke 走 fetch(convertFileSrc(cmd, 'ipc'))，被 CSP 拦下会退化成 postMessage
  assert.ok(byName.get('connect-src')?.includes('ipc:'));
  assert.ok(byName.get('connect-src')?.includes('http://ipc.localhost'));
  assert.ok(
    byName.get('connect-src')?.includes("'self'"),
    'connect-src 必须继承 default-src 的种子',
  );
  // 资产源
  assert.ok(byName.get('default-src')?.includes('tauri:'));
  assert.ok(byName.get('script-src')?.includes('http://tauri.localhost'));
  // 卡图协议：源码里的 card-art: 保留，另补 Windows 的 .localhost 形态
  assert.ok(byName.get('img-src')?.includes('card-art:'));
  assert.ok(byName.get('img-src')?.includes('http://card-art.localhost'));
  // 皮肤底图（convertFileSrc → 资产协议）
  assert.ok(byName.get('img-src')?.includes('asset:'));
  // Electron 侧的来源一个不少
  assert.ok(byName.get('img-src')?.includes('file:'));
  assert.ok(byName.get('img-src')?.includes('data:'));
  // 幂等：再跑一遍不重复堆 token
  assert.equal(tauriCsp(out), out);
});

test('装配：stageHtml 只改 CSP meta，缺 CSP 的 HTML 直接失败（静默漏改会在真机变一屏空白）', async () => {
  const { stageHtml } = await loadStage();
  const html = `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'self'" /><body><div id="x"></div></body>`;
  const out = stageHtml(html);
  assert.match(out, /connect-src[^"]*ipc:/);
  assert.match(out, /<div id="x"><\/div>/);
  assert.throws(() => stageHtml('<!doctype html><body></body>'), /CSP meta/);
});

test('装配：发布新树时覆盖入口并清理残骸，不要求先删除 live stage', async () => {
  const { publishStage } = await loadStage();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stage-'));
  const next = path.join(root, 'next');
  const live = path.join(root, 'live');
  fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
  fs.mkdirSync(path.join(next, 'shared'), { recursive: true });
  fs.mkdirSync(path.join(live, 'renderer'), { recursive: true });
  fs.writeFileSync(path.join(next, 'renderer', 'index.html'), 'new-index');
  fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'new-overlay');
  fs.writeFileSync(path.join(next, 'shared', 'app.js'), 'new-js');
  fs.writeFileSync(path.join(live, 'renderer', 'index.html'), 'old-index');
  fs.writeFileSync(path.join(live, 'stale.js'), 'stale');

  publishStage(next, live);

  assert.equal(fs.readFileSync(path.join(live, 'renderer', 'index.html'), 'utf8'), 'new-index');
  assert.equal(fs.readFileSync(path.join(live, 'shared', 'app.js'), 'utf8'), 'new-js');
  assert.equal(fs.existsSync(path.join(live, 'stale.js')), false);
  fs.rmSync(root, { recursive: true, force: true });
});

test('构建清理：保留 live Tauri 资产，删除其它 dist 产物', async () => {
  const { cleanDist } = (await import(
    pathToFileURL(path.resolve(__dirname, '../../../scripts/clean-dist.mjs')).href
  )) as { cleanDist(root: string): void };
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-clean-'));
  fs.mkdirSync(path.join(root, 'tauri'), { recursive: true });
  fs.mkdirSync(path.join(root, 'renderer'), { recursive: true });
  fs.writeFileSync(path.join(root, 'tauri', 'index.html'), 'live');
  fs.writeFileSync(path.join(root, 'renderer', 'index.html'), 'build');

  cleanDist(root);

  assert.equal(fs.readFileSync(path.join(root, 'tauri', 'index.html'), 'utf8'), 'live');
  assert.equal(fs.existsSync(path.join(root, 'renderer')), false);
  fs.rmSync(root, { recursive: true, force: true });
});
