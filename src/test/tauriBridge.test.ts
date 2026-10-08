/**
 * 生产中的 Tauri 前端桥（`src/renderer/src/tauri/api.ts`）行为测试（改进计划 C3-02）。
 *
 * 原来守护它的 30 条 `tauriBridge.test.ts` 随 `src/main` 一起归档到
 * `archive/electron-ts:src/main/test/tauriBridge.test.ts`（eb010a7），主线此后没有任何用例：
 * 把 `keepNewest` 改成无条件覆盖、删掉分片合回、删掉 `deliveredSeq` 去重、悬浮层白名单放行
 * 全部键——四处同时改坏，`npm test` 仍全绿（审阅 C3 实测）。这里把归档用例里只依赖 `api.ts`
 * 的部分移回来；对照面改成主线上仍在的单源：分片键读 Rust `hm_core::types::STATE_SHARD_KEYS`，
 * 通道登记读 Rust `hm-app::ipc::IPC_COMMANDS`。另补 `clean-dist` / `stage-tauri-frontend` 两个
 * 装配脚本的用例（`cleanDist` 保留 `dist/tauri`、`publishStage` 覆盖并清残骸、CSP 追加）。
 *
 * 伪造的是 `window.__TAURI__`（`withGlobalTauri: true` 注入的那一份）：`core.invoke` 记账并按编排
 * 返回，`event.listen` 把回调挂进本地表供 `emit()` 触发。
 *
 * w0-channel（WASM 批 0 ②）：`fakeTauri({ channel: true })` 另给 `core.Channel`，并像宿主那样接住
 * `subscribe_state_stream` 登记本窗口的 Channel——之后 `emit()` 的三条状态流改为按宿主的帧格式（1 字节流标签 +
 * JSON）写进最近登记的那条 Channel（宿主按窗口 label 一条、重载即替换）；事件照发（宿主的全局 emit 也照发），
 * 只是 Channel 模式下桥不挂这三个事件的监听。状态流合并用例在两种传输下各跑一遍。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { importRenderer, withDom } from './fixtures/dom';
import { OVERLAY_IGNORE_CLOSEST_SEL } from '../shared/overlay/geometry';
import { CONTRACT_VECTORS } from '../shared/contract/vectors';

const ROOT = path.resolve(__dirname, '../..');

/* ═══════════════ 伪 window.__TAURI__ ═══════════════ */

interface TauriEnvelope {
  event: string;
  id: number;
  payload: unknown;
}
type TauriListener = (e: TauriEnvelope) => void;

/** 伪 `core.Channel` 实例（tauri 2.x 的同名类：`toJSON()` 序列化成 `__CHANNEL__:<id>`）。 */
interface FakeChannel {
  readonly id: number;
  onmessage: (message: unknown) => void;
  toJSON(): string;
}

interface FakeTauri {
  core: {
    invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
    convertFileSrc(filePath: string, protocol?: string): string;
    Channel?: new () => FakeChannel;
  };
  event: { listen(event: string, handler: TauriListener, options?: unknown): Promise<() => void> };
}

/** 宿主写进 Channel 的消息形态：小 / 大消息都是 ArrayBuffer；IPC 退到 postMessage 时是数字数组。 */
type FrameForm = 'buffer' | 'view' | 'array';

interface FakeHost {
  tauri: FakeTauri;
  /** 除状态流订阅以外的 invoke（老用例按它断言，订阅另记在 `subscribes`） */
  invokes: { cmd: string; args: Record<string, unknown> | undefined }[];
  /** 下一次 invoke 的返回值 */
  invokeResult: unknown;
  /** 全部命令名，按调用顺序（含 `subscribe_state_stream`） */
  commands: string[];
  /** `subscribe_state_stream` 的入参（原样） */
  subscribes: Record<string, unknown>[];
  /** 订阅的回包（缺省成功；设成 Error 即 reject，也可以是一个晚些 resolve 的 Promise） */
  subscribeReply: unknown;
  /** 宿主是否登记订阅（宿主只在回成功时登记；回失败的用例置 false） */
  acceptSubscribe: boolean;
  /** 已登记的 Channel，按登记顺序；`emit()` 只写最后一条（宿主按窗口 label 一条，重订阅即替换） */
  channels: FakeChannel[];
  /** 写进 Channel 的消息形态 */
  frameForm: FrameForm;
  emit(event: string, payload: unknown): void;
  listenerCount(event: string): number;
}

/** 宿主的流标签（Rust `hm_contract::ipc::StreamKind::tag`，文件后面有对拍用例）。 */
const FAKE_STREAM_TAGS: Record<string, number> = { i18n: 0x69, 'state-shard': 0x68, state: 0x73 };

/** 按宿主的帧格式编一条状态流消息：1 字节流标签 + 载荷 JSON。 */
function streamFrame(tag: number, payload: unknown, form: FrameForm): unknown {
  const body = new TextEncoder().encode(JSON.stringify(payload));
  const bytes = new Uint8Array(body.length + 1);
  bytes[0] = tag;
  bytes.set(body, 1);
  if (form === 'view') return bytes;
  if (form === 'array') return Array.from(bytes);
  return bytes.buffer;
}

function fakeTauri(opts: { channel?: boolean } = {}): FakeHost {
  const listeners = new Map<string, TauriListener[]>();
  let nextId = 1;
  let nextChannelId = 1;
  class Channel implements FakeChannel {
    readonly id = nextChannelId++;
    onmessage: (message: unknown) => void = () => undefined;
    toJSON(): string {
      return `__CHANNEL__:${this.id}`;
    }
  }
  const host: FakeHost = {
    invokes: [],
    invokeResult: undefined,
    commands: [],
    subscribes: [],
    subscribeReply: { ok: true, format: 1 },
    acceptSubscribe: true,
    channels: [],
    frameForm: 'buffer',
    tauri: {
      core: {
        invoke: (cmd, args) => {
          host.commands.push(cmd);
          if (cmd === 'subscribe_state_stream') {
            host.subscribes.push(args ?? {});
            const channel = args?.onFrame;
            if (host.acceptSubscribe && channel instanceof Channel) host.channels.push(channel);
            return host.subscribeReply instanceof Error
              ? Promise.reject(host.subscribeReply)
              : Promise.resolve(host.subscribeReply);
          }
          host.invokes.push({ cmd, args });
          return Promise.resolve(host.invokeResult);
        },
        convertFileSrc: (filePath, protocol = 'asset') =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
        ...(opts.channel ? { Channel } : {}),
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
      // 宿主两路都发（state.rs「每窗 Channel」）：订阅了的窗口经 Channel，事件照发给有监听的窗口
      const tag = FAKE_STREAM_TAGS[event];
      const channel = host.channels.at(-1);
      if (tag !== undefined && channel)
        channel.onmessage(streamFrame(tag, payload, host.frameForm));
      for (const fn of [...(listeners.get(event) ?? [])]) fn({ event, id: nextId++, payload });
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

async function waitFor(cond: () => boolean, ms = 500): Promise<void> {
  const deadline = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > deadline) throw new Error('等待超时');
    await delay(5);
  }
}

/* ═══════════════ 被测模块 ═══════════════ */

type AnyApi = Record<string, (...a: never[]) => unknown>;

interface TauriApiModule {
  ipcCommandName(channel: string): string;
  IPC_ARG_NAMES: Record<string, readonly string[]>;
  ipcArgs(channel: string, args: readonly unknown[]): Record<string, unknown>;
  OVERLAY_RECT_SEL: string;
  OVERLAY_SETTING_KEY_PREFIXES: readonly string[];
  OVERLAY_INPANEL_KEYS: readonly string[];
  createTauriMainApi(g: FakeTauri): AnyApi;
  createTauriOverlayApi(g: FakeTauri): AnyApi;
}

const loadApi = (): Promise<TauriApiModule> =>
  importRenderer<TauriApiModule>('tauri/api.js', { fresh: true });

const call = <T>(api: AnyApi, name: string, ...args: unknown[]): T =>
  (api[name] as (...a: unknown[]) => T)(...args);

/**
 * Rust 侧的分片键单源（`hm_core::types::STATE_SHARD_KEYS`，定义在 hm-contract——2026-09-24
 * 契约类型从 hm-core 抽出，hm_core::types 全量重导出），按源码文本读
 */
function rustShardKeys(): string[] {
  const src = fs.readFileSync(path.join(ROOT, 'crates/hm-contract/src/types.rs'), 'utf8');
  const m = /pub const STATE_SHARD_KEYS: \[&str; (\d+)\] = \[([\s\S]*?)\];/.exec(src);
  assert.ok(m, 'types.rs 里找不到 STATE_SHARD_KEYS');
  const keys = [...m[2]!.matchAll(/"([A-Za-z]+)"/g)].map((x) => x[1]!);
  assert.equal(keys.length, Number(m[1]), 'STATE_SHARD_KEYS 解析出的键数与声明长度不符');
  assert.ok(keys.length >= 6, `只解析出 ${keys.length} 个分片键，扫描不作数`);
  return keys;
}

/* ═══════════════ 通道名 / 参数名映射 ═══════════════ */

test('命令名映射：IPC_ARG_NAMES 与 Rust IPC_COMMANDS 键集一致，`-`→`_` 为单射', async () => {
  const { ipcCommandName, IPC_ARG_NAMES } = await loadApi();
  // `ipc/mod.rs` 以 include! 引入、`build.rs` 共用的同一份清单（AR-13）
  const rust = fs.readFileSync(path.join(ROOT, 'crates/hm-app/src/ipc/commands.rs'), 'utf8');
  const block = /IPC_COMMANDS[^=]*=\s*&?\[([\s\S]*?)\];/.exec(rust);
  assert.ok(block, 'ipc/commands.rs 里找不到 IPC_COMMANDS');
  const rustCommands = [...block[1]!.matchAll(/"([a-z0-9_]+)"/g)].map((m) => m[1]!);
  assert.ok(rustCommands.length >= 50, `只解析出 ${rustCommands.length} 条命令，扫描不作数`);
  const channels = Object.keys(IPC_ARG_NAMES);
  const commands = channels.map(ipcCommandName);
  assert.equal(new Set(commands).size, channels.length, '映射出的命令名有冲突');
  for (const cmd of commands) assert.match(cmd, /^[a-z0-9_]+$/);
  // 多一条是幽灵命令（Rust 没实现），少一条是运行期「未登记的 IPC 通道」
  assert.deepEqual([...commands].sort(), [...rustCommands].sort());
});

/**
 * r7-wasm0a：入参名与 Rust 通道登记面（`hm-app::ipc::IPC_CHANNEL_POLICY`）逐条对拍。
 *
 * 原先是 Rust 用例 `ipc::tests::arg_names_match_frontend_shim` 读本仓 `tauri/api.ts` 的文本；WASM 重写
 * 批 0 起 Rust 不再读 TS 源码，改由 Rust 把登记面写进对拍向量 `ipcArgNames`
 *（`cargo test -p hm-app --test ts_contract` 生成到 src/shared/contract/vectors.ts），这里读生成物比对。
 * 形参名对不上时 Tauri 按名字取不到值、命令**静默**按缺参运行（`get-match-summary` 等五条通道出过事）。
 */
test('r7-wasm0a：IPC_ARG_NAMES 与 Rust IPC_CHANNEL_POLICY 逐条一致（对拍向量 ipcArgNames）', async () => {
  const { IPC_ARG_NAMES } = await loadApi();
  const rust = (CONTRACT_VECTORS as unknown as { ipcArgNames: [string, string[]][] }).ipcArgNames;
  assert.ok(rust.length >= 50, `ipcArgNames 向量塌了：${rust.length}`);
  const want = new Map(rust);
  for (const [channel, args] of Object.entries(IPC_ARG_NAMES)) {
    const mine = want.get(channel);
    assert.ok(mine, `api.ts 有 ${channel}，Rust 登记面没有`);
    assert.deepEqual([...args], mine, `${channel}: 入参名与 Rust IPC_CHANNEL_POLICY 不一致`);
  }
  assert.deepEqual(
    Object.keys(IPC_ARG_NAMES).sort(),
    [...want.keys()].sort(),
    '两边的通道集合必须相同',
  );
});

test('位置参数 → 具名参数：按登记名装箱，undefined 整键省略，未登记通道直接抛', async () => {
  const { ipcArgs } = await loadApi();
  assert.deepEqual(ipcArgs('get-card-details', ['EX1_001', 2]), { cardId: 'EX1_001', premium: 2 });
  assert.deepEqual(ipcArgs('export-matches-csv', [undefined]), {});
  assert.deepEqual(ipcArgs('get-card-details', ['EX1_001']), { cardId: 'EX1_001' });
  assert.throws(() => ipcArgs('no-such-channel', []), /未登记的 IPC 通道/);
});

/* ═══════════════ 状态流合并：主窗 / 悬浮层两套暴露面 × 事件 / Channel 两种传输各跑一遍 ═══════════════ */

const STATE_CASES = (['event', 'channel'] as const).flatMap((transport) =>
  (['main', 'overlay'] as const).map((which) => ({ transport, which })),
);

for (const { transport, which } of STATE_CASES) {
  const title = `tauri/${which}（${transport === 'event' ? '事件' : 'Channel'}）`;
  const newHost = (): FakeHost => fakeTauri({ channel: transport === 'channel' });
  const build = async (host: FakeHost): Promise<AnyApi> => {
    const mod = await loadApi();
    return which === 'main'
      ? mod.createTauriMainApi(host.tauri)
      : mod.createTauriOverlayApi(host.tauri);
  };

  test(`${title}：state 按 seq 单调交付，迟到的旧帧与重复帧都不回退渲染层`, async () => {
    const host = newHost();
    const api = await build(host);
    const seen: number[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push((s as { seq: number }).seq));
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 3 });
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 6 });
    assert.deepEqual(seen, [5, 6], 'seq 不大于已交付值的帧必须被丢弃（设置 / 统计闪回旧值）');
  });

  test(`${title}：晚订阅回放的是 seq 最大的快照，而不是最后到的那帧`, async () => {
    const host = newHost();
    const api = await build(host);
    host.emit('state', { seq: 7, lang: 'zh-CN' });
    host.emit('state', { seq: 4, lang: 'stale' });
    const seen: unknown[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s));
    assert.deepEqual(seen, [{ seq: 7, lang: 'zh-CN', i18n: {} }]);
  });

  test(`${title}：getState 并入回放缓存——比推送更旧的结果不得盖掉新帧`, async () => {
    const host = newHost();
    const api = await build(host);
    host.emit('state', { seq: 9, from: 'push' });
    host.invokeResult = { seq: 2, from: 'invoke' };
    const state = await call<Promise<unknown>>(api, 'getState');
    assert.deepEqual(host.invokes, [{ cmd: 'get_state', args: {} }]);
    assert.deepEqual(state, { seq: 9, from: 'push', i18n: {} });
  });

  test(`${title}：i18n 字典经 'i18n' 事件缓存并合回每个交付的 state`, async () => {
    const host = newHost();
    const api = await build(host);
    const seen: unknown[] = [];
    host.emit('i18n', { hello: '你好' });
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s));
    host.emit('state', { seq: 1, lang: 'zh-CN' });
    host.emit('state', { seq: 2, i18n: { hello: 'hi' } });
    host.emit('state', { seq: 3 });
    assert.deepEqual(seen, [
      { seq: 1, lang: 'zh-CN', i18n: { hello: '你好' } },
      { seq: 2, i18n: { hello: 'hi' } },
      { seq: 3, i18n: { hello: 'hi' } },
    ]);
  });

  test(`${title}：分片先到、热帧后到，渲染层拿到的仍是完整 AppState（键表对拍 Rust）`, async () => {
    const host = newHost();
    const api = await build(host);
    const keys = rustShardKeys();
    const delta: Record<string, unknown> = {};
    for (const k of keys) delta[k] = { tag: `v:${k}` };
    delta.cloud = null; // null 分片也要合回去，不能变成 undefined
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    host.emit('state-shard', delta);
    host.emit('state-shard', { notAShard: 'x' });
    host.emit('state', { seq: 1, game: { inGame: true } });
    assert.equal(seen.length, 1);
    for (const k of keys) {
      assert.ok(k in seen[0]!, `分片 ${k} 没被合回热帧`);
      assert.deepEqual(seen[0]![k], delta[k]);
    }
    assert.equal(seen[0]!.cloud, null);
    assert.equal('notAShard' in seen[0]!, false, '非登记分片不得混进 AppState');
    // 热帧自带的键优先，不被旧分片盖掉
    host.emit('state', { seq: 2, settings: { own: true } });
    assert.deepEqual(seen[1]!.settings, { own: true });
  });

  test(`${title}：get-state 的完整快照自带分片，并入缓存供之后的热帧合回`, async () => {
    const host = newHost();
    const api = await build(host);
    host.emit('state-shard', { settings: { overlayEnabled: true } });
    const own = { overlayEnabled: false };
    host.invokeResult = { seq: 10, settings: own, i18n: { a: 'b' } };
    const state = (await call<Promise<unknown>>(api, 'getState')) as Record<string, unknown>;
    assert.equal(state.settings, own, '完整快照自带的设置优先');
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    host.emit('state', { seq: 11 });
    assert.equal(seen.at(-1)?.settings, own);
    assert.deepEqual(seen.at(-1)?.i18n, { a: 'b' });
  });

  test(`${title}：迟到的旧 get-state 回包不得把新分片 / 新字典盖回去（IR-G-05）`, async () => {
    const host = newHost();
    const api = await build(host);
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s as Record<string, unknown>));
    // 会话中：一次广播 = 字典 + 分片 + 本帧 state（seq 9）
    host.emit('i18n', { k: 'new' });
    host.emit('state-shard', { settings: { v: 2 } });
    host.emit('state', { seq: 9 });
    // 状态页点「我已重启」发的 get-state 回包晚到，内容是 seq 2 时的旧快照
    host.invokeResult = { seq: 2, settings: { v: 1 }, i18n: { k: 'old' } };
    const state = (await call<Promise<unknown>>(api, 'getState')) as Record<string, unknown>;
    assert.deepEqual(state.settings, { v: 2 }, 'getState 返回的仍是新分片');
    assert.deepEqual(state.i18n, { k: 'new' }, '字典不被旧回包替换');
    host.emit('state', { seq: 10 });
    assert.deepEqual(seen.at(-1)?.settings, { v: 2 }, '之后的热帧合回的是新分片');
    assert.deepEqual(seen.at(-1)?.i18n, { k: 'new' });
    // 比缓存新的回包照收
    host.invokeResult = { seq: 12, settings: { v: 3 }, i18n: { k: 'newer' } };
    const newer = (await call<Promise<unknown>>(api, 'getState')) as Record<string, unknown>;
    assert.deepEqual(newer.settings, { v: 3 });
    assert.deepEqual(newer.i18n, { k: 'newer' });
  });

  test(`${title}：onState 的 unsubscribe 真的摘掉订阅，底层 listen 只挂一次`, async () => {
    const host = newHost();
    const api = await build(host);
    const seen: number[] = [];
    const off = call<() => void>(api, 'onState', (s: unknown) =>
      seen.push((s as { seq: number }).seq),
    );
    host.emit('state', { seq: 1 });
    off();
    host.emit('state', { seq: 2 });
    assert.deepEqual(seen, [1]);
    // 底层订阅只挂一次：事件模式是一个 state 监听；Channel 模式不挂事件监听、只登记一条 Channel
    assert.equal(host.listenerCount('state'), transport === 'event' ? 1 : 0);
    assert.equal(host.channels.length, transport === 'event' ? 0 : 1);
  });

  test(`${title}：rendererReady 排在三条状态流订阅之后（Tauri 的 listen 是异步的）`, async () => {
    const host = newHost();
    const api = await build(host);
    call<void>(api, 'rendererReady');
    assert.deepEqual(host.invokes, [], 'listen 尚未全部 resolve 前不得发 renderer-ready');
    // 事件模式与改造前逐 tick 相同；Channel 模式多等订阅回包那一跳
    await tick(transport === 'event' ? 3 : 10);
    assert.deepEqual(host.invokes, [{ cmd: 'renderer_ready', args: {} }]);
    for (const channel of ['state', 'state-shard', 'i18n'])
      assert.equal(
        host.listenerCount(channel),
        transport === 'event' ? 1 : 0,
        transport === 'event'
          ? `${channel} 必须在 renderer-ready 之前挂好`
          : `Channel 模式不挂 ${channel} 事件监听（否则 webview 仍要 eval 事件载荷）`,
      );
    if (transport === 'channel')
      assert.deepEqual(host.commands, ['subscribe_state_stream', 'renderer_ready']);
  });
}

/* ═══════════════ 状态流的每窗 Channel（WASM 批 0 ②，w0-channel） ═══════════════ */

interface ChannelApiModule extends TauriApiModule {
  STATE_STREAM_FORMAT: number;
  STATE_STREAM_TAGS: { i18n: number; shard: number; state: number };
}

const loadChannelApi = (): Promise<ChannelApiModule> =>
  importRenderer<ChannelApiModule>('tauri/api.js', { fresh: true });

/** 一个晚些才 resolve 的回包（订阅回包在路上时 rendererReady 必须等着）。 */
function deferred(): { promise: Promise<unknown>; resolve: (v: unknown) => void } {
  let resolve: (v: unknown) => void = () => undefined;
  const promise = new Promise<unknown>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

test('w0-channel：帧格式与 Rust 同一张表（流标签 i / h / s、格式版本、订阅命令的入参名）', async () => {
  const mod = await loadChannelApi();
  const rs = fs.readFileSync(path.join(ROOT, 'crates/hm-contract/src/ipc.rs'), 'utf8');
  const tagOf = (variant: string): number => {
    const m = new RegExp(`StreamKind::${variant} => b'([a-z])'`).exec(rs);
    assert.ok(m, `hm-contract ipc.rs 里找不到 StreamKind::${variant} 的标签`);
    return m[1]!.charCodeAt(0);
  };
  assert.deepEqual(mod.STATE_STREAM_TAGS, {
    i18n: tagOf('I18n'),
    shard: tagOf('Shard'),
    state: tagOf('State'),
  });
  assert.equal(
    mod.STATE_STREAM_FORMAT,
    Number(/pub const STATE_STREAM_FORMAT: u32 = (\d+);/.exec(rs)?.[1]),
  );
  // 本文件的伪宿主用的也是这张表
  assert.deepEqual(FAKE_STREAM_TAGS, {
    i18n: mod.STATE_STREAM_TAGS.i18n,
    'state-shard': mod.STATE_STREAM_TAGS.shard,
    state: mod.STATE_STREAM_TAGS.state,
  });
  // r14-frame-keys：`audience` 只有 hm-ui 主窗包传；本桥订阅时不带它（见下一条用例的入参原样断言）
  assert.deepEqual(mod.IPC_ARG_NAMES['subscribe-state-stream'], ['onFrame', 'audience']);
});

test('w0-channel：订阅走 subscribe_state_stream（onFrame 是 core.Channel），三个状态事件不挂监听；rendererReady 等订阅回包', async () => {
  for (const which of ['main', 'overlay'] as const) {
    const host = fakeTauri({ channel: true });
    const reply = deferred();
    host.subscribeReply = reply.promise;
    const mod = await loadChannelApi();
    const api =
      which === 'main' ? mod.createTauriMainApi(host.tauri) : mod.createTauriOverlayApi(host.tauri);
    assert.equal(host.subscribes.length, 1, `${which}：构造时即订阅`);
    assert.equal(host.channels.length, 1);
    assert.equal(host.subscribes[0]!.onFrame, host.channels[0], 'onFrame 就是那条 Channel');
    assert.equal(
      JSON.stringify(host.subscribes[0]),
      `{"onFrame":"__CHANNEL__:${host.channels[0]!.id}"}`,
      '经 IPC 序列化成 tauri 认的 __CHANNEL__:<id>',
    );
    call<void>(api, 'rendererReady');
    await tick(10);
    assert.deepEqual(host.invokes, [], `${which}：订阅回包到达之前不得发 renderer-ready`);
    // 回包在路上时宿主已经可能往 Channel 写：照常交付（合并逻辑按 seq 去旧）
    const seen: unknown[] = [];
    call<() => void>(api, 'onState', (st: unknown) => seen.push(st));
    host.emit('i18n', { hi: '你好' });
    host.emit('state', { seq: 1 });
    assert.deepEqual(seen, [{ seq: 1, i18n: { hi: '你好' } }]);
    reply.resolve({ ok: true, format: 1 });
    await waitFor(() => host.invokes.length > 0);
    assert.deepEqual(host.commands, ['subscribe_state_stream', 'renderer_ready']);
    for (const channel of ['state', 'state-shard', 'i18n'])
      assert.equal(host.listenerCount(channel), 0, `${which}：Channel 模式不挂 ${channel} 监听`);
  }
});

test('w0-channel：ArrayBuffer / 字节视图 / 数字数组（postMessage 回落）三种消息形态都解析；坏帧整条丢弃、不打断后续', async () => {
  const host = fakeTauri({ channel: true });
  const api = (await loadChannelApi()).createTauriMainApi(host.tauri);
  const seen: Record<string, unknown>[] = [];
  call<() => void>(api, 'onState', (st: unknown) => seen.push(st as Record<string, unknown>));
  const forms: FrameForm[] = ['buffer', 'view', 'array'];
  forms.forEach((form, i) => {
    host.frameForm = form;
    host.emit('state-shard', { settings: { form } });
    host.emit('state', { seq: i + 1, name: '火球术' });
  });
  assert.deepEqual(
    seen.map((st) => [st.seq, st.name, (st.settings as { form: string }).form]),
    [
      [1, '火球术', 'buffer'],
      [2, '火球术', 'view'],
      [3, '火球术', 'array'],
    ],
    'UTF-8 载荷逐形态解对',
  );
  const channel = host.channels[0]!;
  const garbage: unknown[] = [
    new ArrayBuffer(0),
    Uint8Array.from([0x78, 0x7b, 0x7d]), // 未知标签 'x'
    Uint8Array.from([0x73, 0x7b]), // 's' + 不完整的 JSON
    'not bytes',
    null,
  ];
  for (const g of garbage) assert.doesNotThrow(() => channel.onmessage(g));
  assert.equal(seen.length, 3, '坏帧不交付');
  host.frameForm = 'buffer';
  host.emit('state', { seq: 9 });
  assert.equal(seen.at(-1)?.seq, 9, '坏帧之后照常交付');
});

test('w0-channel：订阅被拒 / 失败信封 / 格式版本不认识 / 替身回 undefined → 退回事件路径，rendererReady 排在事件订阅之后', async () => {
  const replies: [string, unknown][] = [
    ['reject', new Error('mock: unknown command subscribe_state_stream')],
    ['forbidden', { ok: false, error: 'forbidden' }],
    ['format', { ok: true, format: 2 }],
    ['undefined', undefined],
  ];
  for (const [name, reply] of replies) {
    const host = fakeTauri({ channel: true });
    host.subscribeReply = reply;
    host.acceptSubscribe = false; // 宿主只在回成功时登记
    const api = (await loadChannelApi()).createTauriOverlayApi(host.tauri);
    call<void>(api, 'rendererReady');
    await waitFor(() => host.invokes.length > 0);
    assert.deepEqual(host.commands, ['subscribe_state_stream', 'renderer_ready'], name);
    for (const channel of ['state', 'state-shard', 'i18n'])
      assert.equal(host.listenerCount(channel), 1, `${name}：回落后 ${channel} 事件监听已挂好`);
    const seen: Record<string, unknown>[] = [];
    call<() => void>(api, 'onState', (st: unknown) => seen.push(st as Record<string, unknown>));
    host.emit('state-shard', { settings: { v: 1 } });
    host.emit('state', { seq: 1 });
    assert.deepEqual(seen, [{ seq: 1, i18n: {}, settings: { v: 1 } }], `${name}：事件照常合并`);
    // 失败的那条 Channel 回调已置空：真有迟到的消息也不与事件路径重复交付
    const orphan = (host.subscribes[0]!.onFrame as FakeChannel).onmessage;
    orphan(streamFrame(0x73, { seq: 5 }, 'buffer'));
    assert.equal(seen.length, 1, `${name}：失败的 Channel 不交付`);
  }
});

test('w0-channel：没有 core.Channel（审阅 / cascade 替身）时不发订阅命令，直接走事件', async () => {
  const host = fakeTauri();
  const api = (await loadChannelApi()).createTauriMainApi(host.tauri);
  call<void>(api, 'rendererReady');
  await tick();
  assert.deepEqual(host.commands, ['renderer_ready']);
  assert.equal(host.subscribes.length, 0);
  assert.equal(host.listenerCount('state'), 1);
});

test('w0-channel：页面重载——新页面建新 Channel 重新订阅，宿主换成新的之后只交付给新页面', async () => {
  const host = fakeTauri({ channel: true });
  const mod = await loadChannelApi();
  const before = mod.createTauriOverlayApi(host.tauri);
  const old: number[] = [];
  call<() => void>(before, 'onState', (st: unknown) => old.push((st as { seq: number }).seq));
  host.emit('state', { seq: 1 });
  // 重载：同一扇窗的新页面重新构造桥（宿主在 on_page_load Started 时已摘掉旧订阅）
  const after = mod.createTauriOverlayApi(host.tauri);
  assert.equal(host.channels.length, 2);
  assert.notEqual(host.channels[0]!.id, host.channels[1]!.id, '新页面是一条新 Channel');
  const fresh: number[] = [];
  call<() => void>(after, 'onState', (st: unknown) => fresh.push((st as { seq: number }).seq));
  call<void>(after, 'rendererReady');
  await waitFor(() => host.invokes.length > 0);
  host.emit('state', { seq: 2 });
  assert.deepEqual(fresh, [2], '新页面收到重载之后的帧');
  assert.deepEqual(old, [1], '旧页面的 Channel 不再收');
});

test('w0-channel：订阅者回调抛错不冒进 tauri 的 Channel（否则消息序号停住、本窗口再也收不到下一条），错误改到微任务重抛', async () => {
  const host = fakeTauri({ channel: true });
  const api = (await loadChannelApi()).createTauriMainApi(host.tauri);
  const seen: number[] = [];
  call<() => void>(api, 'onState', (st: unknown) => {
    const seq = (st as { seq: number }).seq;
    seen.push(seq);
    if (seq === 1) throw new Error('render boom');
  });
  const rethrown: unknown[] = [];
  // 桥在调用时按全局名取 queueMicrotask：换成同步执行并接住重抛的版本
  const scope = globalThis as unknown as { queueMicrotask: (fn: () => void) => void };
  const original = scope.queueMicrotask;
  scope.queueMicrotask = (fn) => {
    try {
      fn();
    } catch (err) {
      rethrown.push(err);
    }
  };
  try {
    assert.doesNotThrow(() => host.emit('state', { seq: 1 }));
    host.emit('state', { seq: 2 });
  } finally {
    scope.queueMicrotask = original;
  }
  assert.deepEqual(seen, [1, 2]);
  assert.equal(rethrown.length, 1);
  assert.equal((rethrown[0] as Error).message, 'render boom');
});

/* ═══════════════ 暴露面与调用形状 ═══════════════ */

test('暴露面：主窗 ≥61 个成员、悬浮层恰好 16 个成员，特权面不下发悬浮层', async () => {
  const mod = await loadApi();
  const main = Object.keys(mod.createTauriMainApi(fakeTauri().tauri));
  const overlay = Object.keys(mod.createTauriOverlayApi(fakeTauri().tauri));
  // IR-G2-06：主窗这边改下限——多个包并行加新 IPC 命令时都会碰这个数字，
  // 等值常量必然互相冲突；主窗本来就是全量 API 面，成员数只增不减不影响安全边界，
  // 真正要卡紧的是下面悬浮层那条「不多不少」（特权面绝对不能漏下发到悬浮层）。
  // IR-G-15 把 overlaySetIgnore 从主窗收走（62 → 61），下限随之有意调低到 61。
  assert.ok(
    main.length >= 61,
    `主窗暴露面从 61 降到了 ${main.length}：同步 types.d.ts 的 MainApi 与本条`,
  );
  // IR-G-15：穿透上报只属于全屏悬浮层（宿主 ACL 收窄为 overlay），主窗不再持有
  assert.equal(main.includes('overlaySetIgnore'), false, 'overlaySetIgnore 不得出现在主窗暴露面');
  assert.ok(overlay.includes('overlaySetIgnore'));
  // 14 个与归档 preload-overlay.ts 同名（D-5 删了 simulateBgBattle）+ WP-3A 的 onOverlayPeek（锁定态 Alt 临时交互，D-12）
  // + IR2-C-06 的 deckLibNext（工具条「下一套卡组」改走宿主，与热键同一份实现；宿主 ACL 只放行悬浮层 /
  // 独立面板，不是特权面）。
  // 悬浮层维持等值：这是安全边界（特权命令绝不能多下发到这个角色），比合并冲突更值得较真，
  // 且这个面远比主窗稳定，历史上几乎不受其它包并行开发影响。
  assert.equal(overlay.length, 16, '悬浮层暴露面数目变了：同步 OverlayApi 与本条');
  assert.ok(overlay.includes('onOverlayPeek'));
  assert.ok(overlay.includes('deckLibNext'));
  assert.equal(main.includes('deckLibNext'), false, '「下一套卡组」只有悬浮层工具条的入口');
  assert.equal(main.includes('onOverlayPeek'), false, 'Alt 临时交互只推给悬浮层');
  for (const privileged of [
    'exportMatchesCsv',
    'backupData',
    'clearMatches',
    'restoreData',
    'deckLibSave',
    'deckLibDelete',
    'openBackupsDir',
    'skinImport',
    'setLang',
    'onClipboardDeck',
    // WP-4E：读本机回放片段 / 出网取环境卡组，只在主窗
    'getMatchReplay',
    'getMetaDecks',
  ])
    assert.equal(overlay.includes(privileged), false, `${privileged} 不得出现在悬浮层暴露面`);
});

test('主窗：常用通道的命令名与具名参数；setSetting 不做键过滤（过滤在宿主）', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriMainApi(host.tauri);
  await call<Promise<unknown>>(api, 'setLang', 'en-US');
  await call<Promise<unknown>>(api, 'setSetting', { obsPassword: 'secret', overlayPosDeck: 1 });
  await call<Promise<unknown>>(api, 'setArenaMode', 'run-1', 'underground');
  await call<Promise<unknown>>(api, 'getDeckStats', 'AAECAQ==', '快攻');
  await call<Promise<unknown>>(api, 'exportMatchesCsv');
  await call<Promise<unknown>>(api, 'exportMatchReplay', 'source:k');
  await call<Promise<unknown>>(api, 'getMatchReplay', 'source:k');
  await call<Promise<unknown>>(api, 'getMetaDecks', 'wild');
  assert.deepEqual(host.invokes, [
    { cmd: 'set_lang', args: { lang: 'en-US' } },
    { cmd: 'set_setting', args: { patch: { obsPassword: 'secret', overlayPosDeck: 1 } } },
    { cmd: 'set_arena_mode', args: { payload: { runId: 'run-1', mode: 'underground' } } },
    { cmd: 'get_deck_stats', args: { payload: { deckCode: 'AAECAQ==', deckName: '快攻' } } },
    { cmd: 'export_matches_csv', args: {} },
    {
      cmd: 'export_match_replay',
      args: { payload: { key: 'source:k', preserveRealNames: false } },
    },
    // WP-4E：战绩键原样传；环境卡组的格式包成 { format }
    { cmd: 'get_match_replay', args: { key: 'source:k' } },
    { cmd: 'get_meta_decks', args: { query: { format: 'wild' } } },
  ]);
});

test('主窗：saveShareImage 的前缀 / 体积守卫——坏数据不占一次 IPC', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriMainApi(host.tauri);
  assert.deepEqual(
    await call<Promise<unknown>>(api, 'saveShareImage', 'data:image/jpeg;base64,x'),
    {
      ok: false,
      error: 'baddata',
    },
  );
  assert.deepEqual(host.invokes, []);
  await call<Promise<unknown>>(api, 'saveShareImage', 'data:image/png;base64,AAAA');
  assert.deepEqual(host.invokes, [
    { cmd: 'save_share_image', args: { dataUrl: 'data:image/png;base64,AAAA' } },
  ]);
});

test('主窗：onClipboardDeck / onFocusMain / onOverlayNotify 订阅、载荷校验与退订', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriMainApi(host.tauri);
  const codes: string[] = [];
  const off = call<() => void>(api, 'onClipboardDeck', (c: string) => codes.push(c));
  host.emit('clipboard-deck', 'AAECAQ==');
  host.emit('clipboard-deck', 42);
  off();
  host.emit('clipboard-deck', 'BBB');
  assert.deepEqual(codes, ['AAECAQ==']);

  const targets: unknown[] = [];
  call<() => void>(api, 'onFocusMain', (t: unknown) => targets.push(t));
  host.emit('focus-main', { tab: 'settings', anchor: 'overlay' });
  host.emit('focus-main', { anchor: 'x' });
  assert.deepEqual(targets, [{ tab: 'settings', anchor: 'overlay' }]);

  const notices: unknown[] = [];
  call<() => void>(api, 'onOverlayNotify', (n: unknown) => notices.push(n));
  host.emit('overlay-notify', { kind: 'warn', key: 'overlay.locked' });
  host.emit('overlay-notify', { kind: 'warn' });
  assert.deepEqual(notices, [{ kind: 'warn', key: 'overlay.locked' }]);
});

test('IR2-G-13：主窗 onMainHiddenToTray 订阅宿主 main-hidden-to-tray（无载荷）并可退订；悬浮层不下发', async () => {
  const host = fakeTauri();
  const mod = await loadApi();
  const api = mod.createTauriMainApi(host.tauri);
  let hits = 0;
  const off = call<() => void>(api, 'onMainHiddenToTray', () => {
    hits += 1;
  });
  host.emit('main-hidden-to-tray', null);
  off();
  host.emit('main-hidden-to-tray', null);
  assert.equal(hits, 1, '订阅 / 退订不对');
  assert.equal(
    Object.keys(mod.createTauriOverlayApi(fakeTauri().tauri)).includes('onMainHiddenToTray'),
    false,
    '托盘驻留提示只推给主窗',
  );
  // 宿主推的就是这个名字（windows.rs MAIN_HIDDEN_TO_TRAY_EVENT，关窗被拦成隐藏时 emit_to_window）
  const rs = fs.readFileSync(path.join(ROOT, 'crates/hm-app/src/windows.rs'), 'utf8');
  assert.match(rs, /MAIN_HIDDEN_TO_TRAY_EVENT: &str = "main-hidden-to-tray"/);
  assert.match(rs, /emit_to_window\([\s\S]{0,200}MAIN_HIDDEN_TO_TRAY_EVENT/);
});

test('悬浮层：setSetting 只放行 overlayPos* / overlaySize* 与三个就地键', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriOverlayApi(host.tauri);
  await call<Promise<unknown>>(api, 'setSetting', {
    overlayPosDeck: { x: 12, y: 3 },
    overlaySizeDeck: { w: 340, h: 0 },
    overlayOpacity: 0.7,
    overlayFontScale: 1.15,
    clickThroughLocked: true,
    overlayScale: 1.3,
    obsPassword: 'secret',
    twitchOauth: 'oauth:xxx',
    memoryReaderEnabled: false,
    httpOverlayEnabled: true,
  });
  assert.deepEqual(host.invokes, [
    {
      cmd: 'set_setting',
      args: {
        patch: {
          overlayPosDeck: { x: 12, y: 3 },
          overlaySizeDeck: { w: 340, h: 0 },
          overlayOpacity: 0.7,
          overlayFontScale: 1.15,
          clickThroughLocked: true,
        },
      },
    },
  ]);
});

test('WP-4C：悬浮层 setSetting 放行战棋置顶三键（随从池里点选置顶 / 记住置顶）', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriOverlayApi(host.tauri);
  await call<Promise<unknown>>(api, 'setSetting', {
    bgPinsRemember: true,
    bgPinnedMinions: ['BG25_040'],
    bgPinnedRaces: ['MECH'],
    cloudStatsEnabled: false,
  });
  assert.deepEqual(host.invokes, [
    {
      cmd: 'set_setting',
      args: {
        patch: {
          bgPinsRemember: true,
          bgPinnedMinions: ['BG25_040'],
          bgPinnedRaces: ['MECH'],
        },
      },
    },
  ]);
});

/** Rust `crates/hm-domain/src/settings_rules.rs` 里一张 `[&str; N]` 常量表（按源码文本读）。 */
function rustSettingsStrTable(name: string): string[] {
  const src = fs.readFileSync(path.join(ROOT, 'crates/hm-domain/src/settings_rules.rs'), 'utf8');
  const m = new RegExp(`const ${name}: \\[&str; (\\d+)\\] = \\[([\\s\\S]*?)\\];`).exec(src);
  assert.ok(m, `settings_rules.rs 里找不到 ${name}`);
  const items = [...m[2]!.matchAll(/"([A-Za-z]+)"/g)].map((x) => x[1]!);
  assert.equal(items.length, Number(m[1]), `${name} 解析出的项数与声明长度不符`);
  return items;
}

test('IR2-A-11：悬浮层 setSetting 的前端白名单与宿主 OVERLAY_SETTING_KEY_PREFIXES / OVERLAY_INPANEL_KEYS 逐项相同，宿主放行的键前端都放行', async () => {
  const mod = await loadApi();
  const prefixes = rustSettingsStrTable('OVERLAY_SETTING_KEY_PREFIXES');
  const inPanel = rustSettingsStrTable('OVERLAY_INPANEL_KEYS');
  assert.ok(inPanel.length >= 6, `只解析出 ${inPanel.length} 个就地键，扫描不作数`);
  assert.deepEqual([...mod.OVERLAY_SETTING_KEY_PREFIXES], prefixes);
  assert.deepEqual([...mod.OVERLAY_INPANEL_KEYS], inPanel);
  // 行为：宿主认的每个就地键（与每个前缀下的一个键）经悬浮层 setSetting 真的发出去
  const host = fakeTauri();
  const api = mod.createTauriOverlayApi(host.tauri);
  const patch: Record<string, unknown> = { cloudStatsEnabled: false };
  for (const k of inPanel) patch[k] = true;
  for (const p of prefixes) patch[`${p}Deck`] = { x: 1, y: 2 };
  await call<Promise<unknown>>(api, 'setSetting', patch);
  const sent = (host.invokes[0]?.args as { patch?: Record<string, unknown> } | undefined)?.patch;
  assert.ok(sent, JSON.stringify(host.invokes));
  assert.deepEqual(
    Object.keys(sent).sort(),
    [...inPanel, ...prefixes.map((p) => `${p}Deck`)].sort(),
    '宿主放行的键前端一个不少，宿主不放行的（cloudStatsEnabled）前端也不放',
  );
});

test('悬浮层：全部键被过滤掉时不发 IPC，直接 resolve undefined', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriOverlayApi(host.tauri);
  const result = await call<Promise<unknown>>(api, 'setSetting', {
    obsPassword: 'secret',
    overlay: 1,
    posOverlayX: 1,
  });
  assert.equal(result, undefined);
  assert.deepEqual(host.invokes, []);
});

test('悬浮层：onOverlayHotkey 的载荷校验（非法帧直接丢弃）', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriOverlayApi(host.tauri);
  const seen: unknown[] = [];
  call<() => void>(api, 'onOverlayHotkey', (p: unknown) => seen.push(p));
  host.emit('overlay-hotkey', { action: 'toggle-lock' });
  host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'deck' });
  host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'nope' });
  host.emit('overlay-hotkey', { action: 'launch-missiles' });
  host.emit('overlay-hotkey', null);
  assert.deepEqual(seen, [{ action: 'toggle-lock' }, { action: 'toggle-panel', panel: 'deck' }]);
});

test('悬浮层：onOverlayPeek 只认布尔载荷（D-12，宿主 overlay-peek）', async () => {
  const host = fakeTauri();
  const api = (await loadApi()).createTauriOverlayApi(host.tauri);
  const seen: unknown[] = [];
  call<() => void>(api, 'onOverlayPeek', (p: unknown) => seen.push(p));
  host.emit('overlay-peek', true);
  host.emit('overlay-peek', 'true');
  host.emit('overlay-peek', null);
  host.emit('overlay-peek', { active: false });
  host.emit('overlay-peek', false);
  assert.deepEqual(seen, [true, false]);
});

/* ═══════════════ 穿透上报：可交互矩形列表 ═══════════════ */

function stubRect(el: unknown, r: { x: number; y: number; w: number; h: number }): void {
  (el as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => ({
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

test('矩形上报：选择器与 overlayFrame 的命中白名单同源；零尺寸（隐藏）的不进列表', async () => {
  const { OVERLAY_RECT_SEL } = await loadApi();
  assert.equal(OVERLAY_RECT_SEL, OVERLAY_IGNORE_CLOSEST_SEL);
  await withDom(
    '<div class="panel" id="a"></div><div class="panel hidden" id="b"></div><div id="c"></div>',
    async (ctx) => {
      const host = fakeTauri();
      const api = (await loadApi()).createTauriOverlayApi(host.tauri);
      stubRect(ctx.byId('a'), { x: 10, y: 20, w: 300, h: 400 });
      stubRect(ctx.byId('b'), { x: 0, y: 0, w: 0, h: 0 });
      stubRect(ctx.byId('c'), { x: 0, y: 0, w: 99, h: 99 });
      void call<Promise<void>>(api, 'overlaySetIgnore', false);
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

test('矩形上报：同一帧合并；集合不变不重发，ignore 或矩形任一变化才发', async () => {
  await withDom('<div class="panel" id="a"></div>', async (ctx) => {
    const host = fakeTauri();
    const api = (await loadApi()).createTauriOverlayApi(host.tauri);
    const a = ctx.byId('a');
    stubRect(a, { x: 0, y: 0, w: 100, h: 100 });
    for (let i = 0; i < 3; i += 1) void call<Promise<void>>(api, 'overlaySetIgnore', false);
    await waitFor(() => host.invokes.length > 0);
    await delay(60);
    assert.equal(host.invokes.length, 1, '同一帧的重复调用必须合并');
    void call<Promise<void>>(api, 'overlaySetIgnore', false);
    await delay(60);
    assert.equal(host.invokes.length, 1, '集合与 ignore 都没变就不该再发一次');
    void call<Promise<void>>(api, 'overlaySetIgnore', true);
    await waitFor(() => host.invokes.length > 1);
    assert.equal((host.invokes[1]!.args!.payload as { ignore: boolean }).ignore, true);
    stubRect(a, { x: 40, y: 50, w: 100, h: 100 });
    a.setAttribute('style', 'left:40px');
    await waitFor(() => host.invokes.length > 2);
    assert.deepEqual((host.invokes[2]!.args!.payload as { rects: unknown[] }).rects, [
      { x: 40, y: 50, w: 100, h: 100 },
    ]);
  });
});

test('矩形上报（W4、R15）：invoke 被拒或回失败信封时按 50 / 200 / 800 ms 退避重发同一组矩形，收下即停；一直被拒补发三次后同内容不再发', async () => {
  await withDom('<div class="panel" id="a"></div>', async (ctx) => {
    const host = fakeTauri();
    const original = host.tauri.core.invoke.bind(host.tauri.core);
    const sentAt: number[] = [];
    const payloads: unknown[] = [];
    const replies: unknown[] = [];
    let refuseRest = false;
    host.tauri.core.invoke = (cmd, args) => {
      if (cmd !== 'overlay_set_ignore') return original(cmd, args);
      sentAt.push(Date.now());
      payloads.push(args?.payload);
      const next = replies.length > 0 ? replies.shift() : refuseRest ? new Error('busy') : null;
      return next instanceof Error ? Promise.reject(next) : Promise.resolve(next);
    };
    const api = (await loadApi()).createTauriOverlayApi(host.tauri);
    const a = ctx.byId('a');
    stubRect(a, { x: 0, y: 0, w: 100, h: 100 });
    const gap = (i: number): number => sentAt[i]! - sentAt[i - 1]!;

    // 先被拒（Promise reject），再回失败信封 { ok: false }，第三次收下
    replies.push(new Error('busy'), { ok: false, error: 'forbidden' });
    void call<Promise<void>>(api, 'overlaySetIgnore', false);
    await waitFor(() => sentAt.length === 1);
    await delay(25);
    assert.equal(sentAt.length, 1, '被拒后不立刻补发（退避）');
    await waitFor(() => sentAt.length === 3, 1000);
    assert.ok(gap(1) >= 45, `第一次补发约等 50 ms，实际 ${gap(1)} ms`);
    assert.ok(gap(2) >= 190, `第二次补发约等 200 ms，实际 ${gap(2)} ms`);
    assert.deepEqual(payloads[1], payloads[0], '重发的是同一组矩形');
    assert.deepEqual(payloads[2], payloads[0]);
    await delay(100);
    assert.equal(sentAt.length, 3, '收下后不再重发');

    // 内容变了照常发；之后一直被拒：补发三次（计数已因收下清零）后停，同内容的自然触发不再发
    refuseRest = true;
    stubRect(a, { x: 40, y: 0, w: 100, h: 100 });
    a.setAttribute('style', 'left:40px');
    await waitFor(() => sentAt.length === 7, 2000);
    assert.ok(gap(6) >= 790, `第三次补发约等 800 ms，实际 ${gap(6)} ms`);
    await delay(100);
    a.setAttribute('style', 'left:40px;top:0');
    await delay(100);
    assert.equal(sentAt.length, 7, '补发用尽：同内容不再重发');
  });
});

test('矩形上报（D-8）：锁定态不报三枚舞台拖柄，锁定翻转即重采一次', async () => {
  await withDom(
    '<div class="panel" id="p"></div><div class="mulligan-handle" id="h1"></div>' +
      '<div class="ohm-handle" id="h2"></div><div class="secret-cands-list" id="s"></div>',
    async (ctx) => {
      const host = fakeTauri();
      const api = (await loadApi()).createTauriOverlayApi(host.tauri);
      stubRect(ctx.byId('p'), { x: 10, y: 10, w: 100, h: 100 });
      stubRect(ctx.byId('h1'), { x: 300, y: 5, w: 22, h: 22 });
      stubRect(ctx.byId('h2'), { x: 400, y: 5, w: 22, h: 22 });
      stubRect(ctx.byId('s'), { x: 500, y: 300, w: 200, h: 200 });
      const rectsOf = (i: number): unknown =>
        (host.invokes[i]!.args!.payload as { rects: unknown[] }).rects;
      // 未锁定：拖柄照报（解锁态要能拖）
      void call<Promise<void>>(api, 'overlaySetIgnore', true);
      await waitFor(() => host.invokes.length > 0);
      assert.deepEqual(rectsOf(0), [
        { x: 10, y: 10, w: 100, h: 100 },
        { x: 300, y: 5, w: 22, h: 22 },
        { x: 400, y: 5, w: 22, h: 22 },
        { x: 500, y: 300, w: 200, h: 200 },
      ]);
      // 锁定：窗壳 data-locked 一翻，不等下一次 overlaySetIgnore 就重采；拖柄出列，
      // 面板与奥秘候选列表留着——宿主在按住 Alt 时拿它们做命中测试（D-12）
      ctx.document.documentElement.setAttribute('data-locked', 'true');
      await waitFor(() => host.invokes.length > 1);
      assert.deepEqual(rectsOf(1), [
        { x: 10, y: 10, w: 100, h: 100 },
        { x: 500, y: 300, w: 200, h: 200 },
      ]);
      // 解锁：拖柄回到上报集合
      ctx.document.documentElement.setAttribute('data-locked', 'false');
      await waitFor(() => host.invokes.length > 2);
      assert.equal((rectsOf(2) as unknown[]).length, 4);
    },
  );
});

test('矩形上报（IR2-H-17）：命中元素内部的样式写入（计时条 --p、卡条背景）不再触发整表重采；命中元素自身的样式照常', async () => {
  await withDom(
    '<div class="panel" id="p"><div class="panel-turn"><span class="bar" id="bar"></span></div>' +
      '<div class="row" id="row"></div></div>',
    async (ctx) => {
      const host = fakeTauri();
      const api = (await loadApi()).createTauriOverlayApi(host.tauri);
      const panel = ctx.byId('p');
      const rect = { x: 10, y: 10, w: 100, h: 100 };
      let reads = 0;
      (panel as unknown as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => {
        reads += 1;
        return {
          left: rect.x,
          top: rect.y,
          width: rect.w,
          height: rect.h,
          right: rect.x + rect.w,
          bottom: rect.y + rect.h,
          x: rect.x,
          y: rect.y,
        };
      };
      void call<Promise<void>>(api, 'overlaySetIgnore', false);
      await waitFor(() => host.invokes.length > 0);
      await delay(40);
      const before = reads;
      // 回合计时器每秒写一次 --p、卡条懒加载回填 background-image：都落在命中元素（.panel）内部
      for (let i = 0; i < 10; i += 1) {
        ctx.byId('bar').setAttribute('style', `--p: ${i / 10}`);
        ctx.byId('row').setAttribute('style', `background-image: url(x${i}.png)`);
        await delay(20);
      }
      await delay(40);
      assert.equal(reads, before, `内部样式写入触发了 ${reads - before} 次整表矩形重采`);
      // 命中元素自己的样式（拖动 / 缩放写 left / transform）：照常重采、照常上报
      rect.x = 40;
      panel.setAttribute('style', 'left:40px');
      await waitFor(() => host.invokes.length > 1);
      assert.ok(reads > before, '面板自身样式变化没有触发重采');
      assert.deepEqual((host.invokes.at(-1)!.args!.payload as { rects: unknown[] }).rects, [
        { x: 40, y: 10, w: 100, h: 100 },
      ]);
    },
  );
});

/* ═══════════════ 装配脚本：clean-dist / stage-tauri-frontend ═══════════════ */

interface StageModule {
  tauriCsp(csp: string): string;
  stageHtml(html: string): string;
  publishStage(nextRoot: string, stageRoot: string): void;
}

const loadScript = <T>(rel: string): Promise<T> =>
  import(pathToFileURL(path.join(ROOT, rel)).href) as Promise<T>;

test('构建清理：cleanDist 保留 live 的 dist/tauri，删除其它产物（npm run build 不得白屏 tauri dev）', async () => {
  const { cleanDist } = await loadScript<{ cleanDist(root: string): void }>(
    'scripts/clean-dist.mjs',
  );
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-clean-'));
  try {
    fs.mkdirSync(path.join(root, 'tauri', 'renderer'), { recursive: true });
    fs.mkdirSync(path.join(root, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(root, 'tauri', 'renderer', 'overlay.html'), 'live');
    fs.writeFileSync(path.join(root, 'renderer', 'overlay.html'), 'build');
    fs.writeFileSync(path.join(root, 'stale.js'), 'x');
    cleanDist(root);
    assert.equal(
      fs.readFileSync(path.join(root, 'tauri', 'renderer', 'overlay.html'), 'utf8'),
      'live',
    );
    assert.equal(fs.existsSync(path.join(root, 'renderer')), false);
    assert.equal(fs.existsSync(path.join(root, 'stale.js')), false);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('装配：publishStage 覆盖入口并清理残骸，不要求先删除 live stage', async () => {
  const { publishStage } = await loadScript<StageModule>('scripts/stage-tauri-frontend.mjs');
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stage-'));
  try {
    const next = path.join(root, 'next');
    const live = path.join(root, 'live');
    fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
    fs.mkdirSync(path.join(next, 'shared'), { recursive: true });
    fs.mkdirSync(path.join(live, 'renderer'), { recursive: true });
    // r15：TS 宿主页只剩 renderer/overlay.html；入口另有根 index.html（WASM 主窗页）
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'new-overlay');
    fs.writeFileSync(path.join(next, 'index.html'), 'new-index');
    fs.writeFileSync(path.join(next, 'shared', 'i18n.js'), 'new-js');
    fs.writeFileSync(path.join(live, 'renderer', 'overlay.html'), 'old-overlay');
    fs.writeFileSync(path.join(live, 'index.html'), 'old-index');
    fs.writeFileSync(path.join(live, 'stale.js'), 'stale');
    publishStage(next, live);
    assert.equal(
      fs.readFileSync(path.join(live, 'renderer', 'overlay.html'), 'utf8'),
      'new-overlay',
    );
    assert.equal(fs.readFileSync(path.join(live, 'index.html'), 'utf8'), 'new-index');
    assert.equal(fs.readFileSync(path.join(live, 'shared', 'i18n.js'), 'utf8'), 'new-js');
    assert.equal(fs.existsSync(path.join(live, 'stale.js')), false);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('r13 w3-switch / r15：根 index.html（WASM 主窗页）随入口 HTML 最后发布；r15 前留在 live 里的 TS 主窗页与上一版 hm-ui 产物被清掉', async () => {
  const { publishStage } = await loadScript<StageModule>('scripts/stage-tauri-frontend.mjs');
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stage-'));
  try {
    const next = path.join(root, 'next');
    const live = path.join(root, 'live');
    const oldWasm = 'hm-ui-0123456789abcdef_bg.wasm';
    const wasm = 'hm-ui-fedcba9876543210_bg.wasm';
    // live：r15 之前的一次装配（TS 主窗页 + 上一版 hm-ui 产物）
    fs.mkdirSync(path.join(live, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(live, 'renderer', 'index.html'), 'ts-index');
    fs.writeFileSync(path.join(live, 'renderer', 'overlay.html'), 'old-overlay');
    fs.writeFileSync(path.join(live, 'index.html'), 'old-wasm-index');
    fs.writeFileSync(path.join(live, oldWasm), 'old-wasm');
    // next：r15 起的装配（TS 树只有悬浮层页）
    fs.mkdirSync(path.join(next, 'renderer'), { recursive: true });
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'ts-overlay');
    fs.writeFileSync(path.join(next, 'index.html'), 'wasm-index');
    fs.writeFileSync(path.join(next, wasm), 'wasm');
    publishStage(next, live);
    assert.equal(fs.readFileSync(path.join(live, 'index.html'), 'utf8'), 'wasm-index');
    assert.equal(fs.readFileSync(path.join(live, wasm), 'utf8'), 'wasm');
    assert.equal(
      fs.readFileSync(path.join(live, 'renderer', 'overlay.html'), 'utf8'),
      'ts-overlay',
    );
    assert.equal(
      fs.existsSync(path.join(live, 'renderer', 'index.html')),
      false,
      'r15 前装配的 TS 主窗页没清掉',
    );
    assert.equal(fs.existsSync(path.join(live, oldWasm)), false, '上一版 hm-ui 产物没清掉');
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('装配：CSP 追加 IPC 与资产来源且幂等；缺 CSP meta 的 HTML 直接失败', async () => {
  const { tauriCsp, stageHtml } = await loadScript<StageModule>('scripts/stage-tauri-frontend.mjs');
  const out = tauriCsp("default-src 'self'; img-src 'self' card-art: data:; script-src 'self'");
  const byName = new Map(
    out
      .split(';')
      .map((p) => p.trim().split(/\s+/))
      .map(([name, ...tokens]) => [name, tokens]),
  );
  assert.ok(byName.get('connect-src')?.includes('ipc:'));
  assert.ok(byName.get('connect-src')?.includes('http://ipc.localhost'));
  assert.ok(byName.get('connect-src')?.includes("'self'"), 'connect-src 以 default-src 为种子');
  assert.ok(byName.get('img-src')?.includes('http://card-art.localhost'));
  assert.equal(tauriCsp(out), out, '再跑一遍不重复堆 token');
  assert.match(
    stageHtml(`<meta http-equiv="Content-Security-Policy" content="default-src 'self'" />`),
    /connect-src[^"]*ipc:/,
  );
  assert.throws(() => stageHtml('<!doctype html><body></body>'), /CSP/);
});

/* ═══════════════ 皮肤内置纹理（D2-26） ═══════════════ */

test('D2-26：「底图示例」的 asset:texture-1.jpg 随包附带，并映射成页面同源地址（此前两边都解析不到）', async () => {
  const tex = path.join(ROOT, 'src/renderer/assets/skins/texture-1.jpg');
  assert.ok(fs.existsSync(tex), '缺随包纹理 src/renderer/assets/skins/texture-1.jpg');
  const size = fs.statSync(tex).size;
  assert.ok(size > 1024 && size < 300 * 1024, `纹理体积 ${size} 字节，规范要求 <300KB`);
  assert.match(
    fs.readFileSync(path.join(ROOT, 'scripts/copy-assets.mjs'), 'utf8'),
    /from\('assets'\)/,
    'copy-assets 要把 src/renderer/assets 拷进 dist/renderer',
  );
  await withDom('<div></div>', async () => {
    const bridge = await importRenderer<{ hostBgImageCss(v: string): string }>('shared/bridge.js', {
      fresh: true,
    });
    assert.equal(
      bridge.hostBgImageCss('url("asset:texture-1.jpg")'),
      'url("http://localhost/assets/skins/texture-1.jpg")',
    );
    // 其它两种来源不受影响
    assert.equal(
      bridge.hostBgImageCss('url("data:image/png;base64,AA")'),
      'url("data:image/png;base64,AA")',
    );
    assert.equal(bridge.hostBgImageCss('none'), 'none');
  });
});

/* ═══════════════ CSP（D1-19） ═══════════════ */

test('D1-19：TS 宿主页零内联 style=""、style-src 去掉 \'unsafe-inline\'；tauri.conf.json 写装配后的 CSP 作纵深（r13 起跟 WASM 主窗页）', async () => {
  const { tauriCsp } = await loadScript<StageModule>('scripts/stage-tauri-frontend.mjs');
  const metas: string[] = [];
  // r15：TS 主窗页 index.html 已删，TS 宿主页只剩悬浮层 / 独立面板窗的 overlay.html
  for (const host of ['overlay']) {
    const html = fs.readFileSync(path.join(ROOT, `src/renderer/${host}.html`), 'utf8');
    const inline = html.match(/\sstyle="[^"]*"/g) ?? [];
    assert.deepEqual(
      inline,
      [],
      `${host}.html 仍有内联 style（去掉 'unsafe-inline' 后会被 CSP 拦下）`,
    );
    const csp = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(html)?.[1];
    assert.ok(csp, `${host}.html 缺 CSP meta`);
    const styleSrc = /style-src([^;]*)/.exec(csp)?.[1] ?? '';
    assert.ok(styleSrc.includes("'self'"), `${host}.html 的 style-src 缺 'self'`);
    assert.doesNotMatch(styleSrc, /'unsafe-inline'/, `${host}.html 的 style-src 仍放行内联样式`);
    metas.push(csp);
  }
  assert.equal(metas.length, 1, 'TS 宿主页扫描面塌了');
  // r13 w3-switch：主窗切到 WASM（hm-ui）。它的主窗页 meta 只比 TS 页多 script-src 的 'wasm-unsafe-eval'
  //（WebAssembly 编译所需；页面无内联脚本，其余一律不放宽）
  const uiHtml = fs.readFileSync(path.join(ROOT, 'crates/hm-ui/index.html'), 'utf8');
  const uiCsp = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(uiHtml)?.[1];
  assert.ok(uiCsp, 'crates/hm-ui/index.html 缺 CSP meta');
  assert.equal(
    uiCsp,
    metas[0]!.replace("script-src 'self';", "script-src 'self' 'wasm-unsafe-eval';"),
    'hm-ui 主窗页的 CSP 只能比 TS 页多 script-src 的 wasm-unsafe-eval',
  );
  const conf = JSON.parse(
    fs.readFileSync(path.join(ROOT, 'crates/hm-app/tauri.conf.json'), 'utf8'),
  ) as {
    app: { security: { csp: string } };
  };
  const csp = conf.app.security.csp;
  assert.equal(
    csp,
    tauriCsp(uiCsp),
    'tauri.conf.json 的 csp 应等于 hm-ui 主窗页装配后的 meta（宿主注入响应头作纵深，meta 仍保留；stage 构建期逐字比对）',
  );
  for (const part of csp.split(';')) {
    const [name, ...tokens] = part.trim().split(/\s+/);
    assert.ok(
      !tokens.includes("'unsafe-eval'") && !tokens.includes("'unsafe-inline'"),
      `${name} 放行了 unsafe-eval / unsafe-inline`,
    );
    if (name !== 'script-src')
      assert.ok(
        !tokens.includes("'wasm-unsafe-eval'"),
        `wasm-unsafe-eval 只许出现在 script-src（${name}）`,
      );
  }
  assert.match(csp, /(^|; )script-src 'self' 'wasm-unsafe-eval' /);
  // TS 宿主页（overlay.html）装配后 = 宿主 CSP 去掉 'wasm-unsafe-eval'：页面 meta 与响应头取交集，TS 页上 wasm 照旧编译不了
  assert.equal(tauriCsp(metas[0]!), csp.replace(" 'wasm-unsafe-eval'", ''));
});
