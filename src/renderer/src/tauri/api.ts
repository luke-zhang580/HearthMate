/**
 * Tauri v2 前端桥（取代已归档的 Electron preload：`archive/electron-ts:src/main/preload.ts` /
 * `preload-overlay.ts`，暴露面与之逐字段同形）。
 *
 * 职责边界：本文件只做「把 Tauri 的 invoke / event 包成与原 preload 逐字段相同的
 * `MainApi` / `OverlayApi`」，不含任何业务逻辑。渲染层（`app.ts` / `overlay.ts` 及其
 * 下游全部模块）看到的仍是同一份暴露面，契约不变——差异全部收敛在这里与
 * `shared/bridge.ts` 两个文件里（差异表见 `docs/rust/01-前端桥.md`）。
 *
 * 与原 preload 的三处结构性差异（行为等价，机制不同）：
 *
 * 1. **通道名 → 命令名**：Tauri 的 `#[tauri::command]` 命令名恒等于函数名，不能重命名
 *    （`rename_all` 改的是参数名），所以 69 条 kebab-case 通道名在这里统一做 `-`→`_`
 *    （见 `crates/hm-app/src/ipc/mod.rs` 头注释）。通道名字符集只有 `[a-z-]`，该映射是单射。
 * 2. **位置参数 → 具名参数**：`ipcRenderer.invoke(channel, a, b)` 是位置参数，
 *    Tauri 的 `invoke(cmd, args)` 是具名对象。`IPC_ARG_NAMES` 是这层映射的**唯一登记面**，
 *    Rust 侧命令的形参名必须与之逐条一致（Tauri 默认 `rename_all = "camelCase"`）。
 *    `undefined` 的位置参数整键省略，Rust 侧 `Option<T>` 收到 `None`——
 *    对应原 preload 里 `exportMatchesCsv()` 无参调用「不得凭空造一个空筛选」的口径。
 * 3. **事件订阅是异步的**：`event.listen()` 要走一次 IPC 才真正挂上。因此本桥在**构造时**
 *    立刻发起三条状态流的订阅，并把 `rendererReady()` 排在订阅完成之后——Rust 宿主按
 *    `renderer-ready` 回推首帧，订阅窗口期内不会漏帧。原 preload 是同步注册，无此问题。
 * 4. **状态流优先走每窗 Channel**（WASM 批 0 ②，w0-channel）：全局事件在每个有监听的 webview 里都要把
 *    整份载荷当 JS 字面量 eval 一次；现在构造时先建一条 `core.Channel` 交给 `subscribe-state-stream`，
 *    宿主只往本窗口的 Channel 写原始字节（1 字节流标签 + 与事件载荷逐字节相同的 JSON，Rust
 *    `hm_contract::ipc::StreamKind`），这里解析后交给同一套合并逻辑，三个状态事件不再挂监听。
 *    `core.Channel` 不存在（审阅 / cascade 替身、单测替身）或订阅被拒时退回事件路径，`rendererReady()`
 *    排在最终生效的那条订阅之后（`subscribeStateStreams`）。
 *
 * 状态合并语义（`seq` 单调去旧 / `state-shard` 七片合回 / `i18n` 字典并回）逐行复刻
 * `archive/electron-ts:src/main/preload.ts:14-55`，主线由 `src/test/tauriBridge.test.ts` 锁定（C3-02）；参数名与 Rust
 * `hm-app::ipc::IPC_CHANNEL_POLICY` 的对拍经生成物（对拍向量 `ipcArgNames`）在同一份测试里做（r7-wasm0a 起
 * Rust 不再读本文件），分片键单源在 `hm_core::types::STATE_SHARD_KEYS`。
 */
import {
  OVERLAY_IGNORE_CLOSEST_SEL,
  overlayRectSelector,
} from '../../../shared/overlay/geometry.js';
import { parseOverlayHotkey, type OverlayHotkeyEvent } from '../../../shared/overlay/panel.js';

/* ═══════════════════════ Tauri 全局面（withGlobalTauri: true） ═══════════════════════ */

/** `event.listen` 回调收到的信封；业务载荷在 `payload` 上。 */
interface TauriEvent<T> {
  event: string;
  id: number;
  payload: T;
}

type UnlistenFn = () => void;

/**
 * `window.__TAURI__` 里本桥用到的最小子集。
 * `tauri.conf.json` 的 `app.withGlobalTauri: true` 负责注入（阶段 0 已开），
 * 因此前端不依赖 `@tauri-apps/api` 这个 npm 包。
 */
export interface TauriGlobal {
  core: {
    invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown>;
    /**
     * 文件路径 / 自定义协议路径 → 可被 webview 取用的 URL。
     * Windows / Android：`http://<scheme>.localhost/<path>`；其余：`<scheme>://localhost/<path>`
     * （tauri 2.11.5 `scripts/core.js:13-20`）。
     */
    convertFileSrc(filePath: string, protocol?: string): string;
    /**
     * IPC Channel 类（tauri 2.x `bundle.global.js` 的 `core.Channel`）：实例序列化成 `__CHANNEL__:<id>`
     * 作为命令入参交给宿主，宿主写的每条消息按发出顺序回调 `onmessage`（tauri 按消息 index 重排）。
     * 审阅 / cascade 替身与单测替身没有它——状态流据此退回事件路径（`subscribeStateStreams`）。
     */
    Channel?: new () => TauriChannel;
  };
  event: {
    /**
     * `options.target` 缺省为 `{ kind: 'Any' }`。**Any 监听器会收到发往任何窗口的定向事件**
     * （tauri 2.11.5 `event/listener.rs::match_any_or_filter`），所以本桥一律带本窗口目标，
     * 见 `listenOwn`。
     */
    listen<T>(
      event: string,
      handler: (e: TauriEvent<T>) => void,
      options?: { target?: TauriEventTarget },
    ): Promise<UnlistenFn>;
  };
  /** `withGlobalTauri` 注入的窗口面；本桥只用它取当前窗口 label。 */
  webviewWindow?: {
    getCurrentWebviewWindow(): { label: string };
  };
}

/** `core.Channel` 实例里本桥用到的部分：宿主每写一条消息回调一次 `onmessage`。 */
export interface TauriChannel {
  onmessage: (message: unknown) => void;
}

/** `event.listen` 的目标（tauri `EventTarget` 的 JS 形状，本桥只用到这两种）。 */
export type TauriEventTarget = { kind: 'Any' } | { kind: 'WebviewWindow'; label: string };

/**
 * 当前窗口 label：优先 `__TAURI__.webviewWindow.getCurrentWebviewWindow()`，
 * 其次 `__TAURI_INTERNALS__.metadata.currentWebview`（前者的数据源，tauri 在建 webview 时注入）。
 * 都取不到返回 undefined。
 */
export function currentWindowLabel(g: TauriGlobal): string | undefined {
  try {
    const label = g.webviewWindow?.getCurrentWebviewWindow().label;
    if (typeof label === 'string' && label) return label;
  } catch {
    // 退到 metadata
  }
  if (typeof window === 'undefined') return undefined;
  const meta = (
    window as unknown as {
      __TAURI_INTERNALS__?: { metadata?: { currentWebview?: { label?: unknown } } };
    }
  ).__TAURI_INTERNALS__?.metadata?.currentWebview?.label;
  return typeof meta === 'string' && meta ? meta : undefined;
}

/**
 * 只收发给**本窗口**的事件（AR-04）。
 *
 * 定向事件（热键 / 剪贴板 / 聚焦 / `renderer-ready` 补发）Rust 侧走
 * `emit_to(EventTarget::webview_window(label))`；监听器若仍是 Any，每扇窗会把发给别的窗口的
 * 那一份也收下——热键在「悬浮层 + k 个面板」下被翻 k+1 次（偶数次等于没翻）。两边必须同改。
 * 常规状态广播（`state` / `state-shard` / `i18n`）是全局 emit 一次（D-4）：带目标的监听器
 * 照样命中（tauri 无过滤时全放行），每窗恰好一份。
 *
 * 取不到 label（配置错 / 非 webview 宿主）时退回 Any：宁可重复收，也不要一条都收不到。
 */
function listenOwn<T>(
  g: TauriGlobal,
  channel: string,
  handler: (e: TauriEvent<T>) => void,
): Promise<UnlistenFn> {
  const label = currentWindowLabel(g);
  if (!label) return g.event.listen<T>(channel, handler);
  return g.event.listen<T>(channel, handler, { target: { kind: 'WebviewWindow', label } });
}

/** 取 `window.__TAURI__`；无宿主（单测）返回 undefined。 */
export function tauriGlobal(): TauriGlobal | undefined {
  if (typeof window === 'undefined') return undefined;
  return (window as unknown as { __TAURI__?: TauriGlobal }).__TAURI__;
}

/* ═══════════════════════ 通道名与参数名映射 ═══════════════════════ */

/** 通道名（kebab-case）→ 命令名（snake_case）。字符集只有 `[a-z0-9-]`，映射为单射。 */
export function ipcCommandName(channel: string): string {
  return channel.replace(/-/g, '_');
}

/**
 * 69 条通道的**位置参数 → 具名参数**登记面，键集与参数名必须等于 Rust
 * `hm-app::ipc` 的通道登记（`src/test/tauriBridge.test.ts` 按对拍向量 `ipcArgNames` 逐条比对；TS 时代的对照面是
 * `archive/electron-ts:src/main/ipcSchema.ts` 的 `IPC_CHANNEL_POLICY`）。数组下标 i 即第 i 个位置参数的名字。
 *
 * 取名口径：传对象的通道一律叫 `payload`（`set-setting` 例外，沿用
 * `sanitizeSettingsPatch` 的语义叫 `patch`），传标量的按 `MainApi` / `OverlayApi`
 * 的形参名。Rust 侧 `#[tauri::command] fn set_arena_mode(payload: ArenaModePayload)` 照此写。
 */
export const IPC_ARG_NAMES: Readonly<Record<string, readonly string[]>> = {
  // r14-getstate-audience 追加可选的 `audience`（同 `subscribe-state-stream`，hm-ui 主窗包传）：本桥恒不传，
  // `getState()` 的入参仍是 `{}`，回包与改造前逐字节相同
  'get-state': ['audience'],
  'renderer-ready': [],
  'set-lang': ['lang'],
  'set-setting': ['patch'],
  'import-deck': ['text'],
  'clear-deck': [],
  'import-opp-deck': ['text'],
  'clear-opp-deck': [],
  'refresh-cards': [],
  'get-match-page': ['query'],
  'get-match-summary': ['query'],
  'get-archive-summary': [],
  'get-arena-runs': [],
  'set-arena-mode': ['payload'],
  'set-match-note': ['payload'],
  'deck-lib-list': [],
  'analyze-deck': ['code'],
  'deck-lib-save': ['payload'],
  'deck-lib-update': ['payload'],
  'deck-lib-delete': ['id'],
  'deck-lib-save-current': [],
  'overlay-set-ignore': ['payload'],
  'open-logs-dir': [],
  'open-backups-dir': [],
  'recheck-log-config': [],
  'get-card-details': ['cardId', 'premium'],
  'toggle-secret': ['cardId'],
  'get-http-overlay-url': [],
  'rotate-http-overlay-token': [],
  'export-matches-csv': ['opts'],
  'backup-data': [],
  'export-diagnostics': [],
  'restore-data': ['opts'],
  'clear-matches': [],
  'save-share-image': ['dataUrl'],
  'encode-deck': ['payload'],
  'decode-deck': ['text'],
  'import-opp-from-match': ['key'],
  'export-match-replay': ['payload'],
  'search-cards': ['query'],
  'hero-dbf-for-class': ['cardClass'],
  'get-deck-stats': ['payload'],
  'skin-pick-image': [],
  'skin-remove-image': [],
  'skin-export': ['payload'],
  'skin-import': [],
  'skin-preset-list': [],
  'skin-preset-save': ['payload'],
  'skin-preset-rename': ['payload'],
  'skin-preset-delete': ['id'],
  'skin-preset-select': ['id'],
  'focus-main': ['target'],
  'overlay-hint-shown': [],
  'overlay-notify': ['notice'],
  'renderer-log': ['payload'],
  'pick-hs-install-dir': [],
  'get-about-info': [],
  'open-app-dir': ['kind'],
  // WP-4A（PR-02 / PR-01）
  'get-archetype-matrix': ['query'],
  'refresh-archetypes': ['payload'],
  // WP-4E / F1-10：战绩回放（本机片段重放）与环境卡组（云统计开关下）
  'get-match-replay': ['key'],
  'get-meta-decks': ['query'],
  // IR2-C-06：悬浮层工具条「下一套卡组」（宿主唯一实现，与热键同走）
  'deck-lib-next': [],
  // WASM 批 0 ②（w0-channel）：状态流的每窗 Channel（入参是 core.Channel 实例，桥内部用，不在暴露面上）。
  // r14-frame-keys 追加可选的 `audience`（订阅方声明的受众，hm-ui 主窗包传）：本桥恒不传——宿主按窗口 label 定受众，
  // 帧与改造前逐字节相同（主窗一行回退到本页时不受 hm-ui 主窗的裁剪影响）
  'subscribe-state-stream': ['onFrame', 'audience'],
  // WASM 批 2（w2-host-status，M-02）：普通 / 专家模式的宿主原子写（hm-ui 首启 / 设置页用；TS 渲染层批 2 不切）
  'set-ui-mode': ['payload'],
  // WASM 批 3（w3-host-counters，M-08 ③）：「恢复上一个 / 恢复上次设置」的宿主原子写（hm-ui 设置页用；TS 渲染层不调）
  'restore-prev-settings': ['payload'],
  // WASM 批 3（w3-host-schema，M-08）：设置页宿主元数据（hm-ui 设置页用；TS 渲染层批 3 切换前不读）
  'get-settings-ui-schema': [],
  // WASM 批 5（w5-host-bg，O-05）：战棋随从 / 种族置顶与「记住置顶」的宿主写入（hm-ui 战棋面板用；TS 悬浮层照旧 set-setting）
  'bg-pin': ['payload'],
  // r15 外部审阅 U6：Twitch Device Code 授权（hm-ui 设置页主播组用；TS 渲染层不调，回退包照旧手工粘贴令牌）
  'twitch-auth': ['payload'],
};

/**
 * 位置参数打包成具名对象。未登记的通道直接抛——fail-close：
 * 拼错通道名时立刻炸在调用点，而不是让 Rust 侧收到一条永远无人实现的命令。
 */
export function ipcArgs(channel: string, args: readonly unknown[]): Record<string, unknown> {
  const names = IPC_ARG_NAMES[channel];
  if (!names) throw new Error(`未登记的 IPC 通道：${channel}`);
  const out: Record<string, unknown> = {};
  for (let i = 0; i < names.length; i += 1) {
    const value = args[i];
    // undefined 整键省略：Rust 侧 Option<T> 得到 None，与 TS 端 JSON 省略 undefined 同口径
    if (value !== undefined) out[names[i]!] = value;
  }
  return out;
}

/* ═══════════════════════ 状态流合并（原 preload.ts:14-55 的逐行复刻） ═══════════════════════ */

/**
 * 低频分片键表，与 Rust `hm_core::types::STATE_SHARD_KEYS` 一一对应
 * （TS 时代的对照面是 `archive/electron-ts:src/main/stateShards.ts`）。
 */
const SHARD_KEYS = [
  'settings',
  'metaStats',
  'metaStatsSources',
  'metaStatsSample',
  'cloud',
  'bgPool',
  // WASM 批 3（M-08）：宿主出的皮肤 VM（SkinFrameVM），只随皮肤设置变化
  'skin',
] as const;

/** 状态通道名（与 Rust `hm-app::state::STATE_SHARD_CHANNEL` 同值）。 */
const STATE_CHANNEL = 'state';
const STATE_SHARD_CHANNEL = 'state-shard';
const I18N_CHANNEL = 'i18n';

/* ═══════════════════════ 状态流的每窗 Channel（WASM 批 0 ②，w0-channel） ═══════════════════════ */

/** 状态流订阅命令的通道名（Rust `hm-app::ipc::stream::subscribe_state_stream`）。 */
const SUBSCRIBE_STATE_STREAM = 'subscribe-state-stream';

/**
 * 帧格式版本（Rust `hm_contract::ipc::STATE_STREAM_FORMAT`）：订阅回包里的 `format` 对不上就不用 Channel。
 */
export const STATE_STREAM_FORMAT = 1;

/**
 * 流标签 = 每条 Channel 消息的首字节（Rust `hm_contract::ipc::StreamKind::tag`，`tauriBridge.test.ts` 读 Rust
 * 源码对拍）：`i` 字典 / `h` 分片 / `s` 热帧。其余字节是该流载荷的 UTF-8 JSON，与事件的 `payload` 逐字节相同。
 */
export const STATE_STREAM_TAGS = {
  i18n: 0x69,
  shard: 0x68,
  state: 0x73,
} as const;

/** 三条状态流各自的收件处（事件路径与 Channel 路径共用同一套，合并逻辑只有一份）。 */
interface StateSinks {
  i18n: (payload: unknown) => void;
  shard: (payload: unknown) => void;
  state: (payload: unknown) => void;
}

let utf8: TextDecoder | undefined;

/**
 * Channel 消息 → 原始字节。tauri 按大小与 IPC 形态交来的有三种：小消息 eval 出的 `ArrayBuffer`、大消息经
 * `plugin:__TAURI_CHANNEL__|fetch` 取回的 `ArrayBuffer`、IPC 退到 postMessage 时的数字数组；另认字节视图。
 */
function streamBytes(message: unknown): Uint8Array | undefined {
  if (
    message instanceof ArrayBuffer ||
    Object.prototype.toString.call(message) === '[object ArrayBuffer]'
  )
    return new Uint8Array(message as ArrayBuffer);
  if (ArrayBuffer.isView(message))
    return new Uint8Array(message.buffer, message.byteOffset, message.byteLength);
  if (Array.isArray(message)) return Uint8Array.from(message as number[]);
  return undefined;
}

function streamSink(sinks: StateSinks, tag: number): ((payload: unknown) => void) | undefined {
  switch (tag) {
    case STATE_STREAM_TAGS.i18n:
      return sinks.i18n;
    case STATE_STREAM_TAGS.shard:
      return sinks.shard;
    case STATE_STREAM_TAGS.state:
      return sinks.state;
    default:
      return undefined;
  }
}

/** 一条 Channel 消息：按首字节分流、其余字节解析成载荷。认不出 / 解析不了的整条丢弃，不打断之后的交付。 */
function routeStreamMessage(message: unknown, sinks: StateSinks): void {
  const bytes = streamBytes(message);
  if (!bytes || bytes.length === 0) return;
  const sink = streamSink(sinks, bytes[0]);
  if (!sink) return;
  let payload: unknown;
  try {
    utf8 ??= new TextDecoder();
    payload = JSON.parse(utf8.decode(bytes.subarray(1)));
  } catch {
    return;
  }
  sink(payload);
}

/** 订阅回包是否为「成功且帧格式是本桥认识的那一版」（Rust `IpcReply<StateStreamSubscribed>`）。 */
function isStreamSubscribed(reply: unknown): boolean {
  const r = reply as { ok?: unknown; format?: unknown } | null | undefined;
  return r?.ok === true && r.format === STATE_STREAM_FORMAT;
}

/** 事件路径：三条状态流各挂一个本窗口监听（改造前的实现；Channel 不可用时的回落）。 */
function listenStateEvents(g: TauriGlobal, sinks: StateSinks): Promise<unknown> {
  return Promise.all([
    listenOwn<unknown>(g, I18N_CHANNEL, (e) => sinks.i18n(e.payload)),
    listenOwn<unknown>(g, STATE_SHARD_CHANNEL, (e) => sinks.shard(e.payload)),
    listenOwn<unknown>(g, STATE_CHANNEL, (e) => sinks.state(e.payload)),
  ]);
}

/** 建一条 `core.Channel`；宿主面没有这个类（替身宿主 / 单测）或构造抛错时返回 undefined。 */
function newChannel(g: TauriGlobal): TauriChannel | undefined {
  const Ctor = g.core.Channel;
  if (typeof Ctor !== 'function') return undefined;
  try {
    return new Ctor();
  } catch {
    return undefined;
  }
}

/**
 * 订阅三条状态流（文件头注释 4）：优先每窗 Channel，不可用时退回事件。返回的 Promise 在**最终生效的那条订阅**
 * 挂好之后 resolve，`rendererReady()` 排在它后面（宿主的整份补发随之走同一条路）。
 *
 * - 没有 `core.Channel`（替身宿主 / 单测）：直接挂事件，时序与改造前逐 tick 相同；
 * - 订阅被拒、回包不是 `{ ok: true, format: 1 }`：Channel 回调置空（真有迟到的消息也不与事件路径重复交付），
 *   改挂事件。宿主只在回成功时登记订阅，失败的这条 Channel 不会被写。
 *
 * 订阅在 invoke 发出时就可能已被宿主登记：回包到达之前宿主写来的消息照常交给收件处（与事件监听在
 * `Promise.all` 落定前就可能触发同理），合并逻辑按 `seq` 去旧。
 */
function subscribeStateStreams(g: TauriGlobal, sinks: StateSinks): Promise<unknown> {
  const channel = newChannel(g);
  if (!channel) return listenStateEvents(g, sinks);
  channel.onmessage = (message: unknown) => {
    try {
      routeStreamMessage(message, sinks);
    } catch (err) {
      // 渲染层回调（onState 订阅者）抛的错不能冒进 tauri 的 Channel：它先调 onmessage、后推进消息序号，
      // 抛出去之后序号停住，本窗口再也收不到下一条。改到微任务里重抛：照样进 window.onerror / 宿主日志，
      // 与事件路径下监听器抛错的可见性相同
      queueMicrotask(() => {
        throw err;
      });
    }
  };
  const fallBack = (): Promise<unknown> => {
    channel.onmessage = () => {
      // 订阅没成：交付只走事件路径
    };
    return listenStateEvents(g, sinks);
  };
  let reply: Promise<unknown>;
  try {
    reply = g.core.invoke(
      ipcCommandName(SUBSCRIBE_STATE_STREAM),
      ipcArgs(SUBSCRIBE_STATE_STREAM, [channel]),
    );
  } catch {
    return fallBack();
  }
  return reply.then((r) => (isStreamSubscribed(r) ? undefined : fallBack()), fallBack);
}

interface StateBridge {
  getState(): Promise<AppState>;
  rendererReady(): void;
  onState(cb: (s: AppState) => void): () => void;
}

function createStateBridge(g: TauriGlobal): StateBridge {
  /** 已知最新的宿主快照（按 state.seq 单调合并），晚订阅时立刻回放 */
  let lastPushed: unknown;
  /** i18n 字典不随每帧 state 下发（M-04）：缓存最近一份，合回每个交付给渲染层的 state */
  let lastI18n: Record<string, string> | undefined;
  const shards: Record<string, unknown> = {};
  const subscribers = new Set<(s: unknown) => void>();

  /*
   * 分片与字典的「数据年龄」（帧序号，IR-G-05）。推送事件（state-shard / i18n）不带 seq，但同一次
   * 广播里它们排在该帧 `state` 之前发出：到达时先按「已知最新 seq + 1」记下界并挂起，随后那条
   * `state` 到了再确认成它的 seq。get-state 回包（完整快照，自带分片与字典）只在自己的 seq 不小于
   * 这个年龄时才覆盖缓存——会话中迟到的旧回包不得把新分片 / 新字典盖回去（Rust Broadcaster 已按
   * 新 revision 记账，不会重发，盖回去就一直是旧值）。
   */
  const shardSeq: Record<string, number> = {};
  let i18nSeq = 0;
  const pendingShards = new Set<string>();
  let pendingI18n = false;

  const seqOf = (s: unknown): number => (s as { seq?: number } | undefined)?.seq ?? 0;
  const nextSeq = (): number => seqOf(lastPushed) + 1;
  /** 推送来的分片：总是最新的，照收，年龄记下界并挂起待本帧 state 确认 */
  const adoptPushedShards = (payload: unknown): void => {
    if (!payload || typeof payload !== 'object') return;
    const src = payload as Record<string, unknown>;
    for (const k of SHARD_KEYS) {
      if (!(k in src)) continue;
      shards[k] = src[k];
      shardSeq[k] = nextSeq();
      pendingShards.add(k);
    }
  };
  /** 本帧 state 到了：挂起的分片 / 字典的年龄确认成本帧 seq */
  const confirmPending = (seq: number): void => {
    for (const k of pendingShards) shardSeq[k] = Math.max(shardSeq[k] ?? 0, seq);
    pendingShards.clear();
    if (pendingI18n) i18nSeq = Math.max(i18nSeq, seq);
    pendingI18n = false;
  };
  const keepNewest = (s: unknown): void => {
    const seq = seqOf(s);
    const dict = (s as { i18n?: unknown } | undefined)?.i18n;
    if (dict && typeof dict === 'object' && seq >= i18nSeq) {
      lastI18n = dict as Record<string, string>;
      i18nSeq = seq;
    }
    // get-state 的完整快照自带分片：并入缓存，免得随后的热帧把它们补成旧值——但只收不比缓存旧的
    if (s && typeof s === 'object') {
      const src = s as Record<string, unknown>;
      for (const k of SHARD_KEYS) {
        if (!(k in src) || seq < (shardSeq[k] ?? 0)) continue;
        shards[k] = src[k];
        shardSeq[k] = seq;
      }
    }
    if (seq >= seqOf(lastPushed)) lastPushed = s;
  };
  const withI18n = (s: unknown): unknown => {
    if (!s || typeof s !== 'object') return s;
    const src = s as Record<string, unknown>;
    let out: Record<string, unknown> | undefined;
    if (!('i18n' in src)) out = { ...src, i18n: lastI18n ?? {} };
    for (const k of SHARD_KEYS) {
      if (k in src) continue;
      if (!(k in shards)) continue;
      out ??= { ...src };
      out[k] = shards[k];
    }
    return out ?? s;
  };

  const sinks: StateSinks = {
    i18n: (payload) => {
      if (payload && typeof payload === 'object') {
        lastI18n = payload as Record<string, string>;
        i18nSeq = nextSeq();
        pendingI18n = true;
      }
    },
    shard: (payload) => {
      adoptPushedShards(payload);
    },
    state: (payload) => {
      confirmPending(seqOf(payload));
      keepNewest(payload);
      // 快照在 Set 上迭代期间可能被 unsubscribe 改写，先拷一份
      for (const fn of [...subscribers]) fn(lastPushed);
    },
  };

  // 三条状态流在构造时即订阅（Channel 优先、事件回落）；Promise 用于把 rendererReady 排在订阅之后（文件头注释 3 / 4）
  const ready = subscribeStateStreams(g, sinks);

  return {
    getState: async (): Promise<AppState> => {
      const s = await (g.core.invoke(
        ipcCommandName('get-state'),
        ipcArgs('get-state', []),
      ) as Promise<unknown>);
      // 并入回放缓存：防止订阅时把比 getState 更旧的推送快照回放出去（旧盖新）
      keepNewest(s);
      return withI18n(lastPushed) as AppState;
    },
    rendererReady: (): void => {
      void ready.then(() =>
        g.core.invoke(ipcCommandName('renderer-ready'), ipcArgs('renderer-ready', [])),
      );
    },
    onState: (cb: (s: AppState) => void): (() => void) => {
      let deliveredSeq = -1;
      const deliver = (s: unknown): void => {
        const seq = seqOf(s);
        if (seq <= deliveredSeq) return;
        deliveredSeq = seq;
        cb(withI18n(s) as AppState);
      };
      subscribers.add(deliver);
      if (lastPushed !== undefined) deliver(lastPushed);
      return () => {
        subscribers.delete(deliver);
      };
    },
  };
}

/* ═══════════════════════ 单播事件订阅（clipboard-deck / focus-main / …） ═══════════════════════ */

/**
 * 把一条 Tauri 事件包成原 preload 那样「同步返回 unsubscribe」的订阅函数。
 *
 * `event.listen` 返回 Promise，而渲染层拿到的必须是同步的退订句柄；因此这里维护一份
 * 本地订阅集，真正的 listen 只挂一次。退订即从集合里摘掉，与
 * `ipcRenderer.removeListener` 行为一致（防重复订阅泄漏）。
 */
function createEventFanout<T>(
  g: TauriGlobal,
  channel: string,
  accept: (raw: unknown) => T | undefined,
): (cb: (value: T) => void) => () => void {
  const subscribers = new Set<(value: T) => void>();
  let bound = false;
  return (cb) => {
    if (!bound) {
      bound = true;
      void listenOwn<unknown>(g, channel, (e) => {
        const value = accept(e.payload);
        if (value === undefined) return;
        for (const fn of [...subscribers]) fn(value);
      });
    }
    subscribers.add(cb);
    return () => {
      subscribers.delete(cb);
    };
  };
}

/* ═══════════════════════ 穿透上报：可交互矩形列表 ═══════════════════════ */

/**
 * 可交互矩形（视口 CSS 像素，左上原点）。Rust 侧用它做命中测试：
 * `hm-app` 以 60 fps 轮询 `GetCursorPos`，指针落在任一矩形内就
 * `set_ignore_cursor_events(false)`，否则 true（docs/rust/00 §2.4）。
 */
export interface OverlayRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** 上报载荷：`ignore` 是 webview 自己的命中结论，`rects` 是权威依据。 */
export interface OverlayIgnorePayload {
  ignore: boolean;
  rects: OverlayRect[];
}

/**
 * 命中矩形上报的白名单选择器 = 悬浮层 webview 自己判穿透用的 `OVERLAY_IGNORE_CLOSEST_SEL`
 * （src/shared/overlay/geometry.ts）。两者必须是同一张表：webview 认为「可点」而 Rust 侧
 * 没收到矩形，点击就会穿到游戏里；反之则多出一块吃点击的黑洞。
 *
 * 此前这里抄了一份字面量，注释声称有 tauriBridge.test 做逐字相等断言——那条用例并不存在
 * （UI-19）。geometry.ts 是无 DOM 依赖的纯模块，直接引用即可；另有 overlayRectSel.test
 * 断言两个导出是同一个值。
 */
export const OVERLAY_RECT_SEL: string = OVERLAY_IGNORE_CLOSEST_SEL;

/** 两次上报之间的最小间隔（~60 fps）。 */
export const OVERLAY_RECT_MIN_INTERVAL_MS = 16;

/**
 * 上报被宿主拒绝后补发的递增退避（毫秒，第 n 次补发等第 n 项，项数即补发上限；W4、R15）：与 WASM 悬浮层
 * `overlay/hit.rs` 的 `RESEND_BACKOFF_MS` 同口径。宿主短暂繁忙时撑过约 1 s；一直拒绝（ACL / 命令未登记）时用尽
 * 即停，同内容不再重发，内容变了照常发。
 */
const OVERLAY_RECT_RESEND_BACKOFF_MS: readonly number[] = [50, 200, 800];

/**
 * 悬浮层 / 独立面板 `setSetting` 的前端白名单（与宿主 `crates/hm-app/src/settings.rs` 的同名常量
 * 构成纵深：前端先滤、宿主再滤）。不在表里的键**静默丢弃、回 `undefined`**——宿主那边加了可写键而
 * 这里没跟，悬浮层点了没反应也不报错（IR2-A-11），所以 `tauriBridge.test.ts` 读 settings.rs 逐项对拍。
 * WP-4C（F1-05）追加战棋置顶三键。
 */
export const OVERLAY_SETTING_KEY_PREFIXES = ['overlayPos', 'overlaySize'] as const;
export const OVERLAY_INPANEL_KEYS = [
  'overlayOpacity',
  'overlayFontScale',
  'clickThroughLocked',
  'bgPinnedMinions',
  'bgPinnedRaces',
  'bgPinsRemember',
] as const;

/**
 * 锁定态（窗壳 `html[data-locked='true']`，overlay.ts 每帧写）：拖柄不上报（D-8，WP-3A）。
 * 其余矩形照报——锁定时宿主平时不看它们，只在按住 Alt 临时交互时拿来命中测试（D-12）。
 */
function overlayLocked(): boolean {
  return document.documentElement.dataset.locked === 'true';
}

function collectOverlayRects(): OverlayRect[] {
  if (typeof document === 'undefined') return [];
  const out: OverlayRect[] = [];
  const sel = overlayLocked() ? overlayRectSelector(true) : OVERLAY_RECT_SEL;
  for (const el of document.querySelectorAll(sel)) {
    const r = el.getBoundingClientRect();
    // 零尺寸 = 隐藏（`.hidden` 是 display:none）：不占命中面积，也不进上报
    if (r.width <= 0 || r.height <= 0) continue;
    out.push({
      x: Math.round(r.left),
      y: Math.round(r.top),
      w: Math.round(r.width),
      h: Math.round(r.height),
    });
  }
  return out;
}

/** 去重键：ignore + 全部矩形的整数坐标。 */
function ignoreKey(ignore: boolean, rects: readonly OverlayRect[]): string {
  return `${ignore ? 1 : 0}|${rects.map((r) => `${r.x},${r.y},${r.w},${r.h}`).join(';')}`;
}

interface IgnoreReporter {
  report(ignore: boolean): void;
}

/**
 * 穿透上报器。
 *
 * 已归档的 Electron 版只发一个布尔（主进程 `setIgnoreMouseEvents(ignore, { forward: true })`），
 * 命中测试由 Chromium 在 webview 内做。Tauri 版把命中测试挪到 Rust（`overlayFrame` 的
 * `elementFromPoint` 在窗口整体穿透后收不到事件，无法自愈），因此前端负责把可交互区域
 * 的矩形列表报上去。
 *
 * 触发面比 `overlaySetIgnore` 调用点更宽：面板拖拽 / 拉伸 / 显隐 / 重渲染都会改变矩形，
 * 而 `overlayFrame.setIgnore` 经 `nextIgnoreSend` 去重后**不会**因为面板移动而再发一次。
 * 所以这里额外挂 MutationObserver（属性 + 子树）与 window.resize，用 rAF 合并到每帧一次，
 * 再按去重键判断是否真发 IPC——静止时零流量，拖拽时 60 fps 跟手。
 *
 * 去重按发送结果记账（W4）：invoke 被拒、或回包是失败信封 `{ ok: false }`，退避后作废去重键重发（见
 * `settled`）；改前先记键再发、结果不看，失败一次宿主就一直用旧矩形，穿透区停在旧位置挡住游戏点击。
 *
 * 观察从第一次 `report()` 起。全屏悬浮层首帧由 overlayFrame.syncClickThroughLock 主动报一次
 * （IR-F-01：宿主对空矩形恒穿透、穿透态收不到指针事件，只等指针事件会死锁）；独立面板窗不走
 * 穿透、从不报——所以这里不在构造时自启（那会让面板窗的矩形盖掉全屏层的）。
 */
function createIgnoreReporter(g: TauriGlobal): IgnoreReporter {
  let lastIgnore = true;
  let lastKey = '';
  let lastSentAt = 0;
  /** 宿主连续拒绝后已排下的补发次数（成功即清零） */
  let resends = 0;
  let scheduled = false;
  let observing = false;

  const now = (): number => Date.now();

  const send = (): void => {
    scheduled = false;
    const rects = collectOverlayRects();
    const key = ignoreKey(lastIgnore, rects);
    if (key === lastKey) return;
    lastKey = key;
    lastSentAt = now();
    const payload: OverlayIgnorePayload = { ignore: lastIgnore, rects };
    g.core
      .invoke(ipcCommandName('overlay-set-ignore'), ipcArgs('overlay-set-ignore', [payload]))
      .then(
        (reply) => settled(key, (reply as { ok?: unknown } | null | undefined)?.ok === false),
        () => settled(key, true),
      );
  };

  /**
   * 一次上报落定（W4、R15）：成功清零补发计数；被拒且去重键还是这次的内容，就按
   * `OVERLAY_RECT_RESEND_BACKOFF_MS` 退避，到点时键仍是这次的内容才作废并排一次采样（静止画面不会再有别的
   * 触发）。退避期内同内容的自然触发照旧被去重挡住，不提前把补发用光；其间发过别的内容就不动（那次自己回报）。
   */
  const settled = (key: string, refused: boolean): void => {
    if (!refused) {
      resends = 0;
      return;
    }
    const wait: number | undefined = OVERLAY_RECT_RESEND_BACKOFF_MS[resends];
    if (key !== lastKey || wait === undefined) return;
    resends += 1;
    setTimeout(() => {
      if (key !== lastKey) return;
      lastKey = '';
      schedule();
    }, wait);
  };

  const schedule = (): void => {
    if (scheduled) return;
    scheduled = true;
    const wait = OVERLAY_RECT_MIN_INTERVAL_MS - (now() - lastSentAt);
    if (wait > 0) {
      setTimeout(send, wait);
      return;
    }
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => send());
    else setTimeout(send, 0);
  };

  /**
   * 这条 style 变更会不会改动命中矩形（IR2-H-17）：只有命中元素自己、或它的祖先（舞台 / 浮窗宿主、
   * 窗壳 html / body）上的样式写入才可能挪动矩形。命中元素**内部**的样式写入——回合计时器每秒写
   * `--p`、卡条懒加载回填 `background-image`——不改外框，此前每次都触发一轮全量
   * `querySelectorAll` + 逐元素 `getBoundingClientRect`（强制布局）。
   */
  const styleMovesRects = (target: Node): boolean => {
    if (typeof Element === 'undefined' || !(target instanceof Element)) return true;
    if (target === document.documentElement || target === document.body) return true;
    try {
      return target.matches(OVERLAY_RECT_SEL) || target.querySelector(OVERLAY_RECT_SEL) !== null;
    } catch {
      return true;
    }
  };

  const onMutations = (records: MutationRecord[]): void => {
    for (const r of records) {
      if (r.type !== 'attributes' || r.attributeName !== 'style' || styleMovesRects(r.target)) {
        schedule();
        return;
      }
    }
  };

  const observe = (): void => {
    if (observing) return;
    observing = true;
    try {
      if (typeof MutationObserver === 'function' && typeof document !== 'undefined') {
        new MutationObserver(onMutations).observe(document.documentElement, {
          subtree: true,
          childList: true,
          attributes: true,
          // data-locked：锁定翻转时拖柄进出上报集合（D-8），必须重采一次
          attributeFilter: ['class', 'style', 'hidden', 'data-locked'],
        });
      }
      if (typeof window !== 'undefined') window.addEventListener('resize', schedule);
    } catch {
      // 无 DOM 的宿主（测试 / 预渲染）：退化为「只在 report() 时采样」
    }
  };

  return {
    report(ignore: boolean): void {
      lastIgnore = ignore;
      observe();
      schedule();
    },
  };
}

/* ═══════════════════════ 暴露面工厂 ═══════════════════════ */

/** 缺少 `window.__TAURI__` 时抛——桥的选择在 `shared/bridge.ts`，走到这里就是逻辑错。 */
function requireTauri(g?: TauriGlobal): TauriGlobal {
  const found = g ?? tauriGlobal();
  if (!found) throw new Error('window.__TAURI__ 不存在：本窗口不是 Tauri 宿主');
  return found;
}

/**
 * 主窗口暴露面（62 个成员，与 `archive/electron-ts:src/main/preload.ts` 的
 * `contextBridge.exposeInMainWorld('api', …)` 键集逐字相同）。
 */
export function createTauriMainApi(g?: TauriGlobal): MainApi {
  const tauri = requireTauri(g);
  const state = createStateBridge(tauri);
  const call = <T>(channel: string, ...args: unknown[]): Promise<T> =>
    tauri.core.invoke(ipcCommandName(channel), ipcArgs(channel, args)) as Promise<T>;

  return {
    getState: state.getState,
    rendererReady: state.rendererReady,
    onState: state.onState,
    rendererLog: (level, message) => call('renderer-log', { level, message }),
    setLang: (lang) => call('set-lang', lang),
    setSetting: (patch) => call('set-setting', patch),
    importDeck: (text) => call('import-deck', text),
    clearDeck: () => call('clear-deck'),
    importOppDeck: (text) => call('import-opp-deck', text),
    clearOppDeck: () => call('clear-opp-deck'),
    refreshCards: () => call('refresh-cards'),
    getMatchPage: (query) => call('get-match-page', query),
    getMatchSummary: (query) => call('get-match-summary', query),
    getArchiveSummary: () => call('get-archive-summary'),
    getArenaRuns: () => call('get-arena-runs'),
    setArenaMode: (runId, mode) => call('set-arena-mode', { runId, mode }),
    setMatchNote: (key, note) => call('set-match-note', { key, note }),
    exportMatchesCsv: (opts) => call('export-matches-csv', opts),
    backupData: () => call('backup-data'),
    exportDiagnostics: () => call('export-diagnostics'),
    restoreData: (opts) => call('restore-data', opts),
    clearMatches: () => call('clear-matches'),
    encodeDeck: (payload) => call('encode-deck', payload),
    decodeDeck: (text) => call('decode-deck', text),
    importOppFromMatch: (key) => call('import-opp-from-match', key),
    exportMatchReplay: (key, preserveRealNames = false) =>
      call('export-match-replay', { key, preserveRealNames }),
    searchCards: (query) => call('search-cards', query),
    heroDbfForClass: (cardClass) => call('hero-dbf-for-class', cardClass),
    getDeckStats: (deckCode, deckName) => call('get-deck-stats', { deckCode, deckName }),
    // 体积 / 前缀守卫与原 preload.ts:156-162 同口径：坏数据不占一次 IPC
    saveShareImage: (dataURL) => {
      const raw = String(dataURL ?? '');
      if (!raw.startsWith('data:image/png;base64,') || raw.length > 12 * 1024 * 1024) {
        return Promise.resolve({ ok: false, error: 'baddata' });
      }
      return call('save-share-image', raw);
    },
    deckLibList: () => call('deck-lib-list'),
    analyzeDeck: (code) => call('analyze-deck', code),
    deckLibSave: (payload) => call('deck-lib-save', payload),
    deckLibUpdate: (payload) => call('deck-lib-update', payload),
    deckLibDelete: (id) => call('deck-lib-delete', id),
    deckLibSaveCurrent: () => call('deck-lib-save-current'),
    // overlaySetIgnore 只在悬浮层暴露面（IR-G-15：宿主 ACL 收窄为 overlay，主窗从不调用）
    openLogsDir: () => call('open-logs-dir'),
    openBackupsDir: () => call('open-backups-dir'),
    recheckLogConfig: () => call('recheck-log-config'),
    pickHsInstallDir: () => call('pick-hs-install-dir'),
    getAboutInfo: () => call('get-about-info'),
    openAppDir: (kind) => call('open-app-dir', kind),
    // WP-4A：对阵矩阵（入参同战绩摘要）与应用内刷新原型库
    getArchetypeMatrix: (query) => call('get-archetype-matrix', query),
    refreshArchetypes: (payload) => call('refresh-archetypes', payload),
    getMatchReplay: (key) => call('get-match-replay', key),
    getMetaDecks: (format) => call('get-meta-decks', { format }),
    getHttpOverlayUrl: () => call('get-http-overlay-url'),
    rotateHttpOverlayToken: () => call('rotate-http-overlay-token'),
    getCardDetails: (cardId, premium) => call('get-card-details', cardId, premium),
    onClipboardDeck: createEventFanout<string>(tauri, 'clipboard-deck', (raw) =>
      typeof raw === 'string' ? raw : undefined,
    ),
    // IR2-G-13：宿主把关窗拦成「藏进托盘」时推（无载荷，windows.rs MAIN_HIDDEN_TO_TRAY_EVENT）
    onMainHiddenToTray: createEventFanout<true>(tauri, 'main-hidden-to-tray', () => true),
    skinPickImage: () => call('skin-pick-image'),
    skinRemoveImage: () => call('skin-remove-image'),
    skinExport: (payload) => call('skin-export', payload),
    skinImport: () => call('skin-import'),
    skinPresetList: () => call('skin-preset-list'),
    skinPresetSave: (payload) => call('skin-preset-save', payload),
    skinPresetRename: (payload) => call('skin-preset-rename', payload),
    skinPresetDelete: (id) => call('skin-preset-delete', id),
    skinPresetSelect: (id) => call('skin-preset-select', id),
    onFocusMain: createEventFanout<{ tab: string; anchor?: string }>(tauri, 'focus-main', (raw) => {
      const o = raw as { tab?: unknown; anchor?: unknown } | null;
      if (!o || typeof o.tab !== 'string') return undefined;
      return typeof o.anchor === 'string' ? { tab: o.tab, anchor: o.anchor } : { tab: o.tab };
    }),
    onOverlayNotify: createEventFanout<{ kind: string; key: string }>(
      tauri,
      'overlay-notify',
      (raw) => {
        const o = raw as { kind?: unknown; key?: unknown } | null;
        if (!o || typeof o.kind !== 'string' || typeof o.key !== 'string') return undefined;
        return { kind: o.kind, key: o.key };
      },
    ),
  };
}

/**
 * 悬浮层 / 独立面板窗口的最小暴露面（16 个成员：`archive/electron-ts:src/main/preload-overlay.ts`
 * 的 15 个，减去 D-5 删掉的 `simulateBgBattle`，加上 WP-3A 的 `onOverlayPeek`——锁定态 Alt
 * 临时交互是 Tauri 宿主独有的，Electron 靠 `forward:true` 转发鼠标，不需要这条推送——与 IR2-C-06 的
 * `deckLibNext`：工具条「下一套卡组」交给宿主，与热键同一份实现）。
 * 特权 API（文件对话框 / 导出 / 备份 / 卡组库写 / 剪贴板订阅）一概不在此面上——
 * Rust 侧还会按窗口 label 再拒一次（`ipc/mod.rs` 的 `role_of` / `OVERLAY_WINDOWS`），构成纵深。
 */
export function createTauriOverlayApi(g?: TauriGlobal): OverlayApi {
  const tauri = requireTauri(g);
  const state = createStateBridge(tauri);
  const ignore = createIgnoreReporter(tauri);
  const call = <T>(channel: string, ...args: unknown[]): Promise<T> =>
    tauri.core.invoke(ipcCommandName(channel), ipcArgs(channel, args)) as Promise<T>;

  return {
    getState: state.getState,
    rendererReady: state.rendererReady,
    onState: state.onState,
    rendererLog: (level, message) => call('renderer-log', { level, message }),
    // 键白名单与原 preload-overlay.ts:109-118 逐字相同：悬浮层被注入也改不了集成配置。
    // 表在模块顶部（OVERLAY_SETTING_KEY_PREFIXES / OVERLAY_INPANEL_KEYS），与 Rust 同名常量对拍
    setSetting: (patch) => {
      const filtered: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(patch ?? {})) {
        if (
          OVERLAY_SETTING_KEY_PREFIXES.some((p) => k.startsWith(p)) ||
          (OVERLAY_INPANEL_KEYS as readonly string[]).includes(k)
        )
          filtered[k] = v;
      }
      if (Object.keys(filtered).length === 0) return Promise.resolve(undefined);
      return call('set-setting', filtered);
    },
    focusMain: (tab, anchor) => call('focus-main', { tab, anchor }),
    overlayHintShown: () => call('overlay-hint-shown'),
    notifyMain: (kind, key) => call('overlay-notify', { kind, key }),
    // 载荷校验与原 preload-overlay.ts:130-143 同口径（非法帧直接丢弃，CR-60）；
    // 判据只有一份：shared/overlay/panel.parseOverlayHotkey（overlay.ts 收到后还会再过一遍）
    onOverlayHotkey: createEventFanout<OverlayHotkeyEvent>(
      tauri,
      'overlay-hotkey',
      (raw) => parseOverlayHotkey(raw) ?? undefined,
    ),
    // WP-3A（D-12）：锁定态「按住 Alt 临时交互」的进出（hm-app policy::OVERLAY_PEEK_CHANNEL）；
    // 载荷只认布尔，其余丢弃
    onOverlayPeek: createEventFanout<boolean>(tauri, 'overlay-peek', (raw) =>
      typeof raw === 'boolean' ? raw : undefined,
    ),
    overlaySetIgnore: (value) => {
      ignore.report(value);
      return Promise.resolve();
    },
    getCardDetails: (cardId, premium) => call('get-card-details', cardId, premium),
    toggleSecret: (cardId) => call('toggle-secret', cardId),
    deckLibList: () => call('deck-lib-list'),
    importDeck: (text) => call('import-deck', text),
    // IR2-C-06：「下一套」在宿主定位与导入（热键同一个函数），渲染层不再自己在卡组库里找下一套
    deckLibNext: () => call('deck-lib-next'),
  };
}
