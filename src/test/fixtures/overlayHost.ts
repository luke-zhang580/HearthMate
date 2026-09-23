/**
 * 在 happy-dom 里起**真正的悬浮层入口**（`overlay.ts`，含 `main()` 与每帧编排）。
 *
 * 入口模块在 import 期就取宿主桥（`shared/bridge.ts` 读 `window.__TAURI__`）并执行 `main()`，
 * 所以这里在 import 之前装一个 Tauri 替身：`core.invoke` 按命令名回数据并记账，
 * `event.listen` 把订阅存下来，用例用 `push()` 像宿主一样推 `state` 帧、用 `emit()` 推其它事件。
 * 这样验的是**接线**——哪一帧写了什么、上报了几次 IPC——而不只是被拆出来的纯函数
 * （A3-04：UI-05 的回归只测了 skin 模块本身，悬浮层接线回退后全套仍绿）。
 *
 * 约束（写在这里，免得下一个用例踩坑）：
 *   · 一个测试进程只能起一次入口：`shared/bridge.ts` 在**首次** import 时就把 `__TAURI__` 读死了，
 *     各面板模块也都是模块级单例。node --test 每个用例文件单独一个进程，所以「一文件一入口」即可；
 *   · 替身在 `withDom` 的窗口上装，窗口关掉时一并作废；
 *   · 帧调度走 requestAnimationFrame：`push()` / `settle()` 之后等几个宏任务再断言。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { GlobalWindow } from 'happy-dom';
import { importRenderer } from './dom';
import type { AppSettings, AppState } from '../../shared/contract/index.js';

const REPO_ROOT = path.resolve(__dirname, '../../..');

/** 一条 invoke 调用：命令名（snake_case）+ 具名参数 */
export interface InvokeCall {
  cmd: string;
  args?: Record<string, unknown>;
}

export interface OverlayHost {
  /** 按时间顺序的全部 invoke */
  readonly calls: InvokeCall[];
  /** 入口运行期间被打到 console.error 的内容（渲染异常、fatal 横幅的原因） */
  readonly errors: string[];
  /** 某条命令被调用了几次 */
  count(cmd: string): number;
  /** 当前（最后一次推送的）宿主快照 */
  state(): AppState;
  /** 像宿主一样推一帧：seq 自动 +1，patch 返回新快照；推完等渲染落地 */
  push(patch: (prev: AppState) => AppState): Promise<void>;
  /** 推任意事件（overlay-hotkey 等） */
  emit(channel: string, payload: unknown): Promise<void>;
  /** 等帧调度（rAF / 定时器）跑完 */
  settle(ms?: number): Promise<void>;
  /** 命令的回包（缺省 undefined；get_state 恒回当前快照） */
  reply(cmd: string, value: unknown): void;
  /** 还原 console.error（用例结束时调用） */
  dispose(): void;
}

/** 出厂设置：与 Rust 出厂值逐键一致的那份夹具（settings_compat.rs 锁着） */
export function defaultSettings(): AppSettings {
  const file = path.join(REPO_ROOT, 'crates/hm-app/tests/fixtures/ts-default-settings.json');
  return JSON.parse(fs.readFileSync(file, 'utf8')) as AppSettings;
}

export function zhDict(): Record<string, string> {
  return JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'locales/zh-CN.json'), 'utf8')) as Record<
    string,
    string
  >;
}

/** 悬浮层最小可渲染快照：局外、炉石在主界面、无卡组 */
export function baseOverlayState(settings: Partial<AppSettings> = {}): AppState {
  return {
    seq: 1,
    arenaRevision: 0,
    matchesRevision: 0,
    lang: 'zh-CN',
    i18n: zhDict(),
    settings: { ...defaultSettings(), lang: 'zh-CN', ...settings },
    hs: { processRunning: true, scene: 'HUB', updateSourceConfigured: false },
    cardsDb: {},
    deck: null,
    opp: { handSize: 0, deckCount: 30, played: [], summoned: [], hand: [], deck: [] },
    game: { inGame: false },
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
  } as unknown as AppState;
}

const wait = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/**
 * 装替身、import 入口、等首帧。
 * @param win withDom 给的窗口（body 已是 overlay.html 的片段）
 * @param initial get_state 的首帧
 * @param opts.query 独立面板窗用 `panel=deck` 之类（入口在 import 期读 location.search）
 */
export async function bootOverlay(
  win: GlobalWindow,
  initial: AppState,
  opts: { query?: string } = {},
): Promise<OverlayHost> {
  const calls: InvokeCall[] = [];
  const errors: string[] = [];
  const replies = new Map<string, unknown>();
  const listeners = new Map<
    string,
    ((e: { event: string; id: number; payload: unknown }) => void)[]
  >();
  let current = initial;
  let eventId = 0;

  const origError = console.error;
  console.error = (...args: unknown[]): void => {
    errors.push(
      args.map((a) => (a instanceof Error ? (a.stack ?? a.message) : String(a))).join(' '),
    );
  };

  win.document.documentElement.dataset.host = 'overlay';
  if (opts.query) win.happyDOM.setURL(`http://localhost/overlay.html?${opts.query}`);
  (win as unknown as { __TAURI__: unknown }).__TAURI__ = {
    core: {
      invoke: (cmd: string, args?: Record<string, unknown>): Promise<unknown> => {
        calls.push({ cmd, args });
        if (cmd === 'get_state') return Promise.resolve(current);
        return Promise.resolve(replies.get(cmd));
      },
      convertFileSrc: (p: string, protocol = 'asset'): string => `${protocol}://localhost/${p}`,
    },
    event: {
      listen: (
        name: string,
        cb: (e: { event: string; id: number; payload: unknown }) => void,
      ): Promise<() => void> => {
        const list = listeners.get(name) ?? [];
        list.push(cb);
        listeners.set(name, list);
        return Promise.resolve(() => {
          const at = list.indexOf(cb);
          if (at >= 0) list.splice(at, 1);
        });
      },
    },
    webviewWindow: { getCurrentWebviewWindow: () => ({ label: 'overlay' }) },
  };

  const settle = async (ms = 40): Promise<void> => {
    // rAF 在 happy-dom 里是 ~16 ms 的定时器；等两轮，连带 Promise 链上的 IPC 回包
    await wait(ms);
    await wait(ms);
  };
  const fire = (channel: string, payload: unknown): void => {
    eventId += 1;
    for (const cb of [...(listeners.get(channel) ?? [])])
      cb({ event: channel, id: eventId, payload });
  };

  try {
    // WP-1H（D1-14）把入口拆成 overlay.ts（createOverlay）+ overlay.entry.ts（取桥并启动）：
    // 有 entry 就起 entry，没有就起老的自启动 overlay.ts——两种形态都走真实的取桥路径
    const entry = fs.existsSync(path.join(REPO_ROOT, '.test-dist/renderer/js/overlay.entry.js'))
      ? 'overlay.entry.js'
      : 'overlay.js';
    await importRenderer(entry);
    await settle();
  } catch (err) {
    console.error = origError;
    throw err;
  }

  return {
    calls,
    errors,
    count: (cmd) => calls.filter((c) => c.cmd === cmd).length,
    state: () => current,
    async push(patch) {
      const next = patch(current);
      current = { ...next, seq: current.seq + 1 };
      fire('state', current);
      await settle();
    },
    async emit(channel, payload) {
      fire(channel, payload);
      await settle();
    },
    settle,
    reply(cmd, value) {
      replies.set(cmd, value);
    },
    dispose() {
      console.error = origError;
    },
  };
}
