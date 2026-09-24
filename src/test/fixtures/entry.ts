/**
 * 入口模块（app.ts / overlay.ts）DOM 用例的共用夹具（D1-14）。
 *
 * 两个入口拆成 `createMainApp(api)` / `createOverlay(api)` 之后，用例可以带一份假桥把整套
 * 编排（状态页汇总、就绪旅程、窗壳、热键、默认展开集、工具条）跑在 happy-dom 里：
 *   · `fakeBridge()`：Proxy 假桥——`on*` 订阅记下回调供用例推送，`getState` 回当前 state，
 *     其余方法记录调用并回一个形状合理的缺省值（可逐个覆盖）；
 *   · `baseState()`：够两窗渲染的最小 AppState，设置取 Rust 侧同一份缺省
 *     （`crates/hm-app/tests/fixtures/ts-default-settings.json`，E7 口径）。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import type {
  AppSettings,
  AppState,
  ArchiveSummaryReply,
  CardDetailVM,
  DeckAnalysis,
  MatchPageReply,
  MatchSummary,
  MatchSummaryBucket,
  SavedDeck,
} from '../../shared/contract/index.js';

/** `.test-dist/test/fixtures` → 仓库根 */
const REPO_ROOT = path.resolve(__dirname, '../../..');

const readJson = <T>(rel: string): T =>
  JSON.parse(fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8')) as T;

export const ZH: Record<string, string> = readJson('locales/zh-CN.json');
export const EN: Record<string, string> = readJson('locales/en-US.json');

/** Rust `AppSettings::default()` 的 TS 镜像（与 hm-app 契约测试同一份文件） */
export function defaultSettings(): AppSettings {
  return {
    ...readJson<AppSettings>('crates/hm-app/tests/fixtures/ts-default-settings.json'),
    lang: 'zh-CN',
  };
}

type DeepPartialState = {
  [K in keyof AppState]?: AppState[K] extends object | null
    ? Partial<NonNullable<AppState[K]>>
    : AppState[K];
};

/**
 * 最小 AppState：炉石已找到、卡库就绪、侧车已附加并跟窗、不在对局、引导已完成——状态页全绿
 * （绝大多数用例关心的是「在此之上改一两个字段」）。`over` 里的 settings / hs / game / cardsDb
 * 是浅合并。
 */
export function baseState(over: DeepPartialState = {}, seq = 1): AppState {
  const settings = { ...defaultSettings(), onboardingDone: true, ...(over.settings ?? {}) };
  const state = {
    seq,
    arenaRevision: 0,
    matchesRevision: 0,
    lang: 'zh-CN',
    i18n: ZH,
    deck: null,
    opp: {
      handSize: 0,
      deckCount: 0,
      played: [],
      summoned: [],
      hand: [],
      mulliganCount: 0,
      deck: [],
      deckImported: false,
      deckModelReliable: false,
    },
    secrets: null,
    grave: null,
    board: null,
    counters: null,
    effects: null,
    discover: null,
    session: null,
    bg: null,
    bgPool: null,
    metaStats: null,
    metaStatsSources: null,
    metaStatsSample: false,
    cloud: null,
    ...over,
    settings,
    hs: {
      processRunning: true,
      updateSourceConfigured: false,
      hsPath: 'C:\\Hearthstone',
      logsDir: 'C:\\Hearthstone\\Logs\\Hearthstone_2026',
      appVersion: '0.9.0',
      // 缺省设置开着云统计与内存读取：给出「已拉到 / 已附加 / 已跟窗」，让基态全绿
      cloudStatsFetchedAt: 1_758_600_000_000,
      memReader: { attached: true },
      hsWindow: {
        client: { x: 0, y: 0, width: 1920, height: 1080 },
        foreground: true,
        minimized: false,
        mode: 'borderless',
        updatedAt: 1_758_600_000_000,
      },
      ...(over.hs ?? {}),
    },
    cardsDb: { status: 'ready', locale: 'zhCN', count: 9000, ...(over.cardsDb ?? {}) },
    game: {
      inGame: false,
      turn: 0,
      myTurn: false,
      myThinkSec: 0,
      oppThinkSec: 0,
      ...(over.game ?? {}),
    },
  };
  return state as unknown as AppState;
}

/** 一次桥调用 */
export interface BridgeCall {
  method: string;
  args: unknown[];
}

export interface FakeBridge<Api> {
  readonly api: Api;
  readonly calls: BridgeCall[];
  /** `getState()` 回这份；用例改它再 `push()` 等价于宿主推了一帧 */
  state: AppState;
  /** 触发某个 on* 订阅（onState / onOverlayHotkey / onFocusMain …） */
  emit(event: string, payload: unknown): void;
  /** 把 next 作为新一帧推送（seq 自动递增），同时更新 getState 的回值 */
  push(next: AppState): void;
  /** 覆盖某个方法的实现 */
  reply(method: string, impl: (...args: unknown[]) => unknown): void;
  /** 某方法被调用时的参数列表（按调用顺序） */
  argsOf(method: string): unknown[][];
}

/**
 * `get-deck-stats` 的回包（`crates/hm-app/src/ipc/cards.rs` 的 `get_deck_stats`：`{ ok, error, stats }`，
 * `stats` 是 `hm_data::matches::store::DeckStats`）。不是契约生成物，这里照 Rust 逐字段写。
 */
interface DeckStatsReply {
  ok: true;
  error: null;
  stats: {
    scope: 'active';
    activeLimit: number;
    listKey: string;
    w: number;
    l: number;
    tied: number;
    total: number;
    rate: number;
    byOpp: Record<string, MatchSummaryBucket>;
    byNameCount: number;
  };
}

/** `backup-data` 的回包（`crates/hm-app/src/ipc/data.rs` 的 `run_backup_with`：成功 `{ ok, copied, path }`） */
interface BackupReply {
  ok: boolean;
  copied: string[];
  path?: string;
  error?: string;
}

/**
 * 未覆盖方法的缺省回值：与宿主（Rust handler）**同形**，契约类型能约束的一律 `satisfies`——生成物
 * （`src/shared/contract`）改了形状，这里编译期就报错。其余方法一律 `{ ok: true, error: null }`。
 *
 * IR-E2-09：旧版 `set-match-note` / `analyze-deck`（宿主回裸值）也落到信封对象、`get-deck-stats` /
 * `backup-data` 缺必读字段、摘要的 `bg` 缺 4 个必填字段、`get-card-details` 直接 reject（宿主未命中回
 * `card: null`、从不 reject）——没显式 `reply()` 的用例测的是宿主不会发出的形状。
 */
const DEFAULT_REPLIES: Record<string, () => unknown> = {
  getMatchPage: () => ({ records: [], total: 0 }) satisfies MatchPageReply,
  getMatchSummary: () =>
    ({
      w: 0,
      l: 0,
      tied: 0,
      total: 0,
      byClass: {},
      vsClass: {},
      months: {},
      byCoin: {},
      byDuration: {},
      facets: { gameTypes: [], myClasses: [], formatTypes: [], months: [], oppClasses: [] },
      bg: {
        games: 0,
        placeN: 0,
        placeSum: 0,
        top4: 0,
        top1: 0,
        places: [0, 0, 0, 0, 0, 0, 0, 0],
        heroes: {},
      },
      scope: 'active',
    }) satisfies MatchSummary,
  getArchiveSummary: () =>
    ({ total: 0, months: {}, nonBgTotal: 0, bgTotal: 0 }) satisfies ArchiveSummaryReply,
  getArenaRuns: () => [],
  deckLibList: () => [] satisfies SavedDeck[],
  getHttpOverlayUrl: () => null,
  skinPresetList: () => ({ ok: true, schemaVersion: 1, presets: [] }),
  // 宿主未命中回 `{ card: null, parents: [], related: [], dynamic: null }`，从不 reject
  getCardDetails: () =>
    ({ card: null, parents: [], related: [], dynamic: null }) satisfies CardDetailVM,
  // 裸 bool / 裸 `DeckAnalysis | null`（没有信封）
  setMatchNote: () => true satisfies boolean,
  analyzeDeck: () => null satisfies DeckAnalysis | null,
  getDeckStats: () =>
    ({
      ok: true,
      error: null,
      stats: {
        scope: 'active',
        activeLimit: 2000,
        listKey: '',
        w: 0,
        l: 0,
        tied: 0,
        total: 0,
        rate: 0,
        byOpp: {},
        byNameCount: 0,
      },
    }) satisfies DeckStatsReply,
  backupData: () => ({ ok: true, copied: [], path: '' }) satisfies BackupReply,
  // WP-4A：对阵矩阵是裸对象；刷新原型库缺省按「云统计关着」回
  getArchetypeMatrix: () => ({
    decks: [],
    rows: [],
    total: 0,
    identified: 0,
    backfilled: 0,
    scope: 'active',
  }),
  refreshArchetypes: () => ({ ok: false, error: 'cloudDisabled' }),
};

export function fakeBridge<Api extends object>(initial: AppState): FakeBridge<Api> {
  const calls: BridgeCall[] = [];
  const listeners = new Map<string, ((payload: unknown) => void)[]>();
  const overrides = new Map<string, (...args: unknown[]) => unknown>();
  const bridge: FakeBridge<Api> = {
    api: undefined as unknown as Api,
    calls,
    state: initial,
    emit(event, payload) {
      for (const cb of listeners.get(event) ?? []) cb(payload);
    },
    push(next) {
      const seq = Math.max(next.seq, bridge.state.seq + 1);
      bridge.state = { ...next, seq } as AppState;
      bridge.emit('onState', bridge.state);
    },
    reply(method, impl) {
      overrides.set(method, impl);
    },
    argsOf(method) {
      return calls.filter((c) => c.method === method).map((c) => c.args);
    },
  };
  const api = new Proxy(
    {},
    {
      get(_t, prop) {
        if (typeof prop !== 'string' || prop === 'then') return undefined;
        if (/^on[A-Z]/.test(prop)) {
          return (cb: (payload: unknown) => void) => {
            const list = listeners.get(prop) ?? [];
            list.push(cb);
            listeners.set(prop, list);
            return () => {
              const at = list.indexOf(cb);
              if (at >= 0) list.splice(at, 1);
            };
          };
        }
        return (...args: unknown[]) => {
          calls.push({ method: prop, args });
          const impl = overrides.get(prop);
          if (impl) return impl(...args);
          if (prop === 'getState') return Promise.resolve(bridge.state);
          if (prop === 'rendererReady') return undefined;
          const def = DEFAULT_REPLIES[prop];
          return def ? Promise.resolve().then(def) : Promise.resolve({ ok: true, error: null });
        };
      },
    },
  );
  (bridge as { api: Api }).api = api as Api;
  return bridge;
}

/** 等 n 毫秒（真实时钟；happy-dom 的定时器也走真实时钟） */
export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** 让已排队的 Promise 回调跑完（多轮微任务 + 一个宏任务） */
export async function flush(): Promise<void> {
  for (let i = 0; i < 3; i += 1) await Promise.resolve();
  await sleep(0);
}
