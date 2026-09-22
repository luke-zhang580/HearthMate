/**
 * 渲染层异常落主进程日志（改进计划 EN-07，`renderer-log` 通道）。
 *
 * 旧行为：`shared/fatal.ts` 与悬浮层的 error / unhandledrejection 只画横幅 + console.error，
 * release 包没有 devtools 也没有 stderr，渲染层异常在诊断包里完全看不到。
 * 这里在 happy-dom 里跑真 fatal.ts 与真 tauri/api.ts shim，断言：
 * sink 就位前的异常被缓冲并按序补发、横幅路径同时上报、sink 抛错 / 拒绝不外溢、
 * shim 把 `rendererLog(level, message)` 打包成 `renderer_log({ payload: { level, message } })`。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';

type Sink = (level: 'error' | 'warn', message: string) => unknown;

interface FatalModule {
  RENDERER_LOG_MAX_CHARS: number;
  setRendererLogSink(sink: Sink | null): void;
  reportRendererError(kind: string, err: unknown): void;
  rendererLogText(kind: string, err: unknown): string;
  showFatalBanner(err: unknown, kind?: 'init' | 'unhandled'): void;
}

interface ApiModule {
  IPC_ARG_NAMES: Readonly<Record<string, readonly string[]>>;
  createTauriMainApi(g: unknown): { rendererLog(level: string, message: string): Promise<unknown> };
  createTauriOverlayApi(g: unknown): {
    rendererLog(level: string, message: string): Promise<unknown>;
  };
}

const loadFatal = (): Promise<FatalModule> =>
  importRenderer<FatalModule>('shared/fatal.js', { fresh: true });

test('sink 就位前的异常先缓冲，就位时按序补发；之后直接上报', async () => {
  await withDom('<main></main>', async () => {
    const fatal = await loadFatal();
    const got: Array<[string, string]> = [];
    fatal.reportRendererError('[boot]', new Error('first'));
    fatal.reportRendererError('[boot]', 'second');
    assert.equal(got.length, 0);
    fatal.setRendererLogSink((level, message) => {
      got.push([level, message]);
    });
    assert.equal(got.length, 2, '缓冲的两条必须在 sink 就位时补发');
    assert.match(got[0]![1], /^\[boot\]: first/);
    assert.equal(got[1]![1], '[boot]: second');
    fatal.reportRendererError('[x]', 'third');
    assert.deepEqual(got[2], ['error', '[x]: third']);
  });
});

test('缓冲有上限：只留最近 10 条', async () => {
  await withDom('<main></main>', async () => {
    const fatal = await loadFatal();
    for (let i = 0; i < 15; i += 1) fatal.reportRendererError('k', `m${i}`);
    const got: string[] = [];
    fatal.setRendererLogSink((_l, m) => {
      got.push(m);
    });
    assert.equal(got.length, 10);
    assert.equal(got[0], 'k: m5');
    assert.equal(got[9], 'k: m14');
  });
});

test('正文带栈并截到上限', async () => {
  await withDom('<main></main>', async () => {
    const fatal = await loadFatal();
    const err = new Error('boom');
    const text = fatal.rendererLogText('[overlay] unhandled', err);
    assert.match(text, /^\[overlay\] unhandled: boom\n/);
    assert.ok(text.includes('Error: boom'), '栈应当附上');
    const big = new Error('x');
    big.stack = 'y'.repeat(10_000);
    const long = fatal.rendererLogText('k', big);
    assert.equal(long.length, fatal.RENDERER_LOG_MAX_CHARS);
  });
});

test('sink 抛错或返回拒绝的 Promise 都不外溢', async () => {
  await withDom('<main></main>', async () => {
    const fatal = await loadFatal();
    fatal.setRendererLogSink(() => {
      throw new Error('ipc down');
    });
    assert.doesNotThrow(() => fatal.reportRendererError('k', 'a'));
    let caught = false;
    const onUnhandled = (): void => {
      caught = true;
    };
    process.on('unhandledRejection', onUnhandled);
    try {
      fatal.setRendererLogSink(() => Promise.reject(new Error('rejected')));
      fatal.reportRendererError('k', 'b');
      await new Promise((r) => setTimeout(r, 10));
    } finally {
      process.off('unhandledRejection', onUnhandled);
    }
    assert.equal(caught, false, '日志通道的拒绝不能变成未处理拒绝（会循环上报）');
  });
});

test('showFatalBanner 画横幅的同时经 sink 上报', async () => {
  await withDom('<main></main>', async ({ byId }) => {
    const fatal = await loadFatal();
    const got: string[] = [];
    fatal.setRendererLogSink((_l, m) => {
      got.push(m);
    });
    const origError = console.error;
    console.error = () => undefined;
    try {
      fatal.showFatalBanner(new Error('init failed'), 'init');
    } finally {
      console.error = origError;
    }
    assert.equal(byId('fatal-banner').classList.contains('hidden'), false);
    assert.equal(got.length, 1);
    assert.match(got[0]!, /^\[renderer\] init: init failed/);
  });
});

test('shim：rendererLog 打包成 renderer_log({ payload: { level, message } })，两种窗口都有', async () => {
  await withDom('<main></main>', async () => {
    const api = await importRenderer<ApiModule>('tauri/api.js');
    assert.deepEqual(api.IPC_ARG_NAMES['renderer-log'], ['payload']);
    const calls: Array<[string, unknown]> = [];
    const g = {
      core: {
        invoke: (cmd: string, args?: unknown) => {
          calls.push([cmd, args]);
          return Promise.resolve({ ok: true });
        },
        convertFileSrc: (p: string) => p,
      },
      event: { listen: () => Promise.resolve(() => undefined) },
    };
    await api.createTauriMainApi(g).rendererLog('error', 'main boom');
    await api.createTauriOverlayApi(g).rendererLog('warn', 'overlay boom');
    const logs = calls.filter(([cmd]) => cmd === 'renderer_log');
    assert.deepEqual(logs, [
      ['renderer_log', { payload: { level: 'error', message: 'main boom' } }],
      ['renderer_log', { payload: { level: 'warn', message: 'overlay boom' } }],
    ]);
  });
});
