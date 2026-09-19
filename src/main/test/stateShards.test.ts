/**
 * 广播分片（M3）的行为测试。
 *
 * 分片改的是「渲染层拿到的 AppState 从哪来」这条契约：热帧不再带 settings/metaStats/
 * cloud/bgPool，preload 负责把最近一份合回去。这里两端都测——主进程侧的拆分/增量，
 * 以及 preload 侧「分片先到、热帧后到」之后渲染层仍拿得到 state.settings。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import {
  STATE_SHARD_CHANNEL,
  STATE_SHARD_KEYS,
  mergeSentShards,
  mergeStateShards,
  splitStateShards,
  stateShardDelta,
  type StateShards,
} from '../stateShards';
import { stateContentKey } from '../overlayPolicy';

type Listener = (event: unknown, ...args: unknown[]) => void;

interface FakeBridge {
  api: Record<string, (...args: never[]) => unknown>;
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

function loadPreload(relative: '../preload' | '../preload-overlay'): FakeBridge {
  const listeners = new Map<string, Listener[]>();
  const bridge: FakeBridge = {
    api: {},
    invokeResult: undefined,
    emit(channel, payload) {
      for (const fn of [...(listeners.get(channel) ?? [])]) fn({}, payload);
    },
  };
  req.cache[ELECTRON_ENTRY]!.exports = {
    contextBridge: {
      exposeInMainWorld: (_key: string, value: Record<string, (...a: never[]) => unknown>) => {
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
      invoke: () => Promise.resolve(bridge.invokeResult),
      send: () => undefined,
    },
  };
  delete req.cache[req.resolve(relative)];
  req(relative);
  return bridge;
}

const call = <T>(bridge: FakeBridge, name: string, ...args: unknown[]): T =>
  (bridge.api[name] as (...a: unknown[]) => T)(...args);

/* ─────────────────────────── 主进程侧 ─────────────────────────── */

const SETTINGS = { overlayEnabled: true };
const META = { CARD: { wr: 55 } };

function fullState(seq: number, patch: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    seq,
    lang: 'zh-CN',
    game: { inGame: true, turn: seq },
    settings: SETTINGS,
    metaStats: META,
    metaStatsSources: null,
    metaStatsSample: false,
    cloud: null,
    bgPool: null,
    ...patch,
  };
}

test('splitStateShards：热帧不含任何低频块，分片仍是同一引用（不复制大对象）', () => {
  const { hot, shards } = splitStateShards(fullState(1));
  for (const key of STATE_SHARD_KEYS) {
    assert.equal(key in hot, false, `热帧不该还带着 ${key}`);
  }
  assert.equal(shards.settings, SETTINGS, '分片必须复用引用，否则每帧都是新对象');
  assert.equal(shards.metaStats, META);
  assert.deepEqual(hot.game, { inGame: true, turn: 1 });
  assert.equal(hot.seq, 1);
});

test('M3：热帧指纹不再序列化 settings / metaStats（同一对局态两帧指纹相同）', () => {
  const { hot } = splitStateShards(fullState(1));
  const { hot: hot2 } = splitStateShards(fullState(1, { settings: { overlayEnabled: false } }));
  assert.equal(
    stateContentKey(hot as { seq: number }),
    stateContentKey(hot2 as { seq: number }),
    '设置变化不得再让对局态指纹变化（它已不在热帧里）',
  );
  // 对局态变化仍要反映在指纹上
  const { hot: hot3 } = splitStateShards(fullState(1, { game: { inGame: true, turn: 9 } }));
  assert.notEqual(
    stateContentKey(hot as { seq: number }),
    stateContentKey(hot3 as { seq: number }),
  );
});

test('stateShardDelta：新窗口拿全量；引用不变即无增量；只变的那块才进增量', () => {
  const { shards } = splitStateShards(fullState(1));
  const first = stateShardDelta(undefined, shards);
  assert.ok(first);
  assert.deepEqual(Object.keys(first).sort(), [...STATE_SHARD_KEYS].sort(), '新窗口必须拿全量');

  const sent = mergeSentShards(undefined, first);
  assert.equal(stateShardDelta(sent, shards), null, '引用没变就不该再推一次');

  const nextSettings = { overlayEnabled: false };
  const { shards: shards2 } = splitStateShards(fullState(2, { settings: nextSettings }));
  const delta = stateShardDelta(sent, shards2);
  assert.deepEqual(delta, { settings: nextSettings }, '只推真的换了引用的那一块');
});

test('mergeStateShards：热帧缺什么补什么；自带的（完整快照）不被缓存覆盖', () => {
  const cache: StateShards = { settings: SETTINGS, metaStats: META, cloud: null };
  const merged = mergeStateShards({ seq: 3, game: {} }, cache);
  assert.equal(merged.settings, SETTINGS);
  assert.equal(merged.cloud, null);
  const own = { overlayEnabled: false };
  assert.equal(mergeStateShards({ seq: 4, settings: own }, cache).settings, own);
});

/* ─────────────────────────── preload 侧 ─────────────────────────── */

for (const which of ['../preload', '../preload-overlay'] as const) {
  test(`${which}：分片先到、热帧后到，渲染层拿到的仍是完整 AppState`, () => {
    const b = loadPreload(which);
    const seen: Record<string, unknown>[] = [];
    call<() => void>(b, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));

    b.emit(STATE_SHARD_CHANNEL, { settings: SETTINGS, metaStats: META, cloud: null });
    b.emit('state', { seq: 1, lang: 'zh-CN', game: { inGame: true } });

    assert.equal(seen.length, 1);
    assert.equal(seen[0].settings, SETTINGS, 'state.settings 的读取路径必须仍然可用');
    assert.equal(seen[0].metaStats, META);
    assert.equal(seen[0].cloud, null, 'null 分片也要合回去，不能变成 undefined');
    assert.deepEqual(seen[0].i18n, {});
  });

  test(`${which}：分片只在变化时推一次，其后的热帧沿用缓存`, () => {
    const b = loadPreload(which);
    const seen: Record<string, unknown>[] = [];
    call<() => void>(b, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));

    b.emit(STATE_SHARD_CHANNEL, { settings: SETTINGS });
    b.emit('state', { seq: 1 });
    b.emit('state', { seq: 2 });
    b.emit('state', { seq: 3 });
    assert.equal(seen.length, 3);
    for (const s of seen) assert.equal(s.settings, SETTINGS, '后续热帧不带分片也要补齐');

    const next = { overlayEnabled: false };
    b.emit(STATE_SHARD_CHANNEL, { settings: next });
    b.emit('state', { seq: 4 });
    assert.equal(seen[3].settings, next, '新分片到达后立刻生效');
  });

  test(`${which}：get-state 的完整快照自带分片，不被旧缓存盖掉，并成为新缓存`, async () => {
    const b = loadPreload(which);
    b.emit(STATE_SHARD_CHANNEL, { settings: SETTINGS });
    const own = { overlayEnabled: false };
    b.invokeResult = { seq: 10, settings: own, i18n: { a: 'b' } };
    const state = (await call<Promise<unknown>>(b, 'getState')) as Record<string, unknown>;
    assert.equal(state.settings, own, '完整快照自带的设置优先');

    const seen: Record<string, unknown>[] = [];
    call<() => void>(b, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    b.emit('state', { seq: 11 });
    assert.equal(seen.at(-1)?.settings, own, '完整快照里的分片要并入缓存');
  });
}

test('preload 两份的分片键表与主进程 STATE_SHARD_KEYS 一致（防单边增删导致渲染层读到 undefined）', () => {
  // 键表是两端各写一份的字面量（sandbox preload 不能 require 主进程模块），
  // 这里用行为而非正则锁：把每个键各推一次，preload 必须全部合回热帧。
  for (const which of ['../preload', '../preload-overlay'] as const) {
    const b = loadPreload(which);
    const delta: Record<string, unknown> = {};
    for (const key of STATE_SHARD_KEYS) delta[key] = `#${key}`;
    const seen: Record<string, unknown>[] = [];
    call<() => void>(b, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    b.emit(STATE_SHARD_CHANNEL, delta);
    b.emit('state', { seq: 1 });
    for (const key of STATE_SHARD_KEYS) {
      assert.equal(seen[0][key], `#${key}`, `${which} 漏了分片键 ${key}`);
    }
  }
});
