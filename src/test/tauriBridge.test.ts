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

interface FakeTauri {
  core: {
    invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
    convertFileSrc(filePath: string, protocol?: string): string;
  };
  event: { listen(event: string, handler: TauriListener, options?: unknown): Promise<() => void> };
}

interface FakeHost {
  tauri: FakeTauri;
  invokes: { cmd: string; args: Record<string, unknown> | undefined }[];
  /** 下一次 invoke 的返回值 */
  invokeResult: unknown;
  emit(event: string, payload: unknown): void;
  listenerCount(event: string): number;
}

function fakeTauri(): FakeHost {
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
        convertFileSrc: (filePath, protocol = 'asset') =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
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

/* ═══════════════ 状态流合并：主窗 / 悬浮层两套暴露面各跑一遍 ═══════════════ */

for (const which of ['main', 'overlay'] as const) {
  const build = async (host: FakeHost): Promise<AnyApi> => {
    const mod = await loadApi();
    return which === 'main'
      ? mod.createTauriMainApi(host.tauri)
      : mod.createTauriOverlayApi(host.tauri);
  };

  test(`tauri/${which}：state 按 seq 单调交付，迟到的旧帧与重复帧都不回退渲染层`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    const seen: number[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push((s as { seq: number }).seq));
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 3 });
    host.emit('state', { seq: 5 });
    host.emit('state', { seq: 6 });
    assert.deepEqual(seen, [5, 6], 'seq 不大于已交付值的帧必须被丢弃（设置 / 统计闪回旧值）');
  });

  test(`tauri/${which}：晚订阅回放的是 seq 最大的快照，而不是最后到的那帧`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    host.emit('state', { seq: 7, lang: 'zh-CN' });
    host.emit('state', { seq: 4, lang: 'stale' });
    const seen: unknown[] = [];
    call<() => void>(api, 'onState', (s: unknown) => seen.push(s));
    assert.deepEqual(seen, [{ seq: 7, lang: 'zh-CN', i18n: {} }]);
  });

  test(`tauri/${which}：getState 并入回放缓存——比推送更旧的结果不得盖掉新帧`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    host.emit('state', { seq: 9, from: 'push' });
    host.invokeResult = { seq: 2, from: 'invoke' };
    const state = await call<Promise<unknown>>(api, 'getState');
    assert.deepEqual(host.invokes, [{ cmd: 'get_state', args: {} }]);
    assert.deepEqual(state, { seq: 9, from: 'push', i18n: {} });
  });

  test(`tauri/${which}：i18n 字典经 'i18n' 事件缓存并合回每个交付的 state`, async () => {
    const host = fakeTauri();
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

  test(`tauri/${which}：分片先到、热帧后到，渲染层拿到的仍是完整 AppState（键表对拍 Rust）`, async () => {
    const host = fakeTauri();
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

  test(`tauri/${which}：get-state 的完整快照自带分片，并入缓存供之后的热帧合回`, async () => {
    const host = fakeTauri();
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

  test(`tauri/${which}：迟到的旧 get-state 回包不得把新分片 / 新字典盖回去（IR-G-05）`, async () => {
    const host = fakeTauri();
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

  test(`tauri/${which}：onState 的 unsubscribe 真的摘掉订阅，底层 listen 只挂一次`, async () => {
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
    assert.equal(host.listenerCount('state'), 1);
  });

  test(`tauri/${which}：rendererReady 排在三条状态流订阅之后（Tauri 的 listen 是异步的）`, async () => {
    const host = fakeTauri();
    const api = await build(host);
    call<void>(api, 'rendererReady');
    assert.deepEqual(host.invokes, [], 'listen 尚未全部 resolve 前不得发 renderer-ready');
    await tick();
    assert.deepEqual(host.invokes, [{ cmd: 'renderer_ready', args: {} }]);
    for (const channel of ['state', 'state-shard', 'i18n'])
      assert.equal(host.listenerCount(channel), 1, `${channel} 必须在 renderer-ready 之前挂好`);
  });
}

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

/** Rust `crates/hm-app/src/settings.rs` 里一张 `[&str; N]` 常量表（按源码文本读）。 */
function rustSettingsStrTable(name: string): string[] {
  const src = fs.readFileSync(path.join(ROOT, 'crates/hm-app/src/settings.rs'), 'utf8');
  const m = new RegExp(`const ${name}: \\[&str; (\\d+)\\] = \\[([\\s\\S]*?)\\];`).exec(src);
  assert.ok(m, `settings.rs 里找不到 ${name}`);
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
    fs.writeFileSync(path.join(root, 'tauri', 'renderer', 'index.html'), 'live');
    fs.writeFileSync(path.join(root, 'renderer', 'index.html'), 'build');
    fs.writeFileSync(path.join(root, 'stale.js'), 'x');
    cleanDist(root);
    assert.equal(
      fs.readFileSync(path.join(root, 'tauri', 'renderer', 'index.html'), 'utf8'),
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
    fs.writeFileSync(path.join(next, 'renderer', 'index.html'), 'new-index');
    fs.writeFileSync(path.join(next, 'renderer', 'overlay.html'), 'new-overlay');
    fs.writeFileSync(path.join(next, 'shared', 'app.js'), 'new-js');
    fs.writeFileSync(path.join(live, 'renderer', 'index.html'), 'old-index');
    fs.writeFileSync(path.join(live, 'stale.js'), 'stale');
    publishStage(next, live);
    assert.equal(fs.readFileSync(path.join(live, 'renderer', 'index.html'), 'utf8'), 'new-index');
    assert.equal(fs.readFileSync(path.join(live, 'shared', 'app.js'), 'utf8'), 'new-js');
    assert.equal(fs.existsSync(path.join(live, 'stale.js')), false);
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

test('D1-19：两份 HTML 零内联 style=""、style-src 去掉 \'unsafe-inline\'；tauri.conf.json 写同一份装配后的 CSP 作纵深', async () => {
  const { tauriCsp } = await loadScript<StageModule>('scripts/stage-tauri-frontend.mjs');
  const metas: string[] = [];
  for (const host of ['index', 'overlay']) {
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
  assert.equal(metas[0], metas[1], '两个宿主的 CSP 应当同一份');
  const conf = JSON.parse(
    fs.readFileSync(path.join(ROOT, 'crates/hm-app/tauri.conf.json'), 'utf8'),
  ) as {
    app: { security: { csp: unknown } };
  };
  assert.equal(
    conf.app.security.csp,
    tauriCsp(metas[0]!),
    'tauri.conf.json 的 csp 应等于装配后的 meta（宿主注入响应头作纵深，meta 仍保留）',
  );
});
