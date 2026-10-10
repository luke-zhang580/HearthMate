/**
 * hm-ui 引导脚本 `crates/hm-ui/boot.js` 的行为锁（主窗 r13 起出货 WASM，boot.js 是 wasm 起来之前唯一在跑的代码）。
 *
 * 在 happy-dom 里真跑 boot.js：脚本本体与「胶水 JS」都经 `data:` 模块 import（boot.js 按 `<script data-hm-boot>` 的
 * `data-js` 动态 import 胶水 JS，这里把它换成一个探针模块）。探针在**模块求值时**记下 `<html>` 的状态，所以它看到的就是
 * 「import 胶水 JS 那一刻」的文档——用来锁「首屏预写早于 import」的先后。`fetch`（图标 sprite）换成桩，不碰网络。
 *
 * - R13-X2：主窗包在 import 之前按 TS `primeSkinFromCache` 口径预写 `<html>`（白名单 / 长度 / meta），读不到或损坏静默跳过；
 *   悬浮层包不预写。
 * - r13 w3-parity-fix P2-2（da22d716，R13-X5 补用例）：wasm 起不来（胶水 JS / wasm 加载、编译、实例化失败）时经
 *   `renderer_log` 落日志并写双语致命横幅；页面已有隐藏的静态横幅就复用；wasm 的 panic 兜底已挂出可见横幅时不覆盖。
 * - 外部审阅 U7（r15 UI-S6）：主窗包有 Tauri 宿主时横幅带「打开日志目录」钮，点击调 `open_app_dir { kind: 'logs' }`，
 *   失败不抛到外面、在横幅里补一句并给出日志路径（`get_about_info` 的 `logsDir`）；另带「导出诊断」（`export_diagnostics`），
 *   成功给落地目录、失败说一句、取消不提示；无宿主 / 悬浮层包都不加。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { withDom, type DomContext } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const BOOT_SRC = fs.readFileSync(path.join(ROOT, 'crates/hm-ui/boot.js'), 'utf8');

/** 每次都是新的 `data:` 模块（同一 URL 会命中 ESM 缓存、不再求值） */
let seq = 0;
function dataModule(code: string): string {
  seq += 1;
  return `data:text/javascript;base64,${Buffer.from(`${code}\n// #${seq}`).toString('base64')}`;
}

/** 探针在胶水 JS 求值（= boot.js 的 import）时记下的 `<html>` 状态，以及 init 是否被调用 */
interface Probe {
  atImport?: { accent: string; base: string | null; classScheme: string | null };
  init?: boolean;
}

const PROBE_KEY = '__hmBootProbe';

/** 探针胶水 JS：求值时拍一下 `<html>`；默认导出充当 wasm-bindgen 的 init */
const PROBE_GLUE = `
const probe = globalThis.${PROBE_KEY};
const root = document.documentElement;
probe.atImport = {
  accent: root.style.getPropertyValue('--hm-accent').trim(),
  base: root.dataset.base ?? null,
  classScheme: root.dataset.classScheme ?? null,
};
export default async function init() {
  probe.init = true;
}
`;

/** boot.js 认的引导标签（trunk pattern_script 的形状；不带 src，happy-dom 不会去取） */
function bootTag(glue: string, entry?: 'overlay'): string {
  const entryAttr = entry ? ` data-entry="${entry}"` : '';
  return `<script data-hm-boot data-js="${dataModule(glue)}" data-wasm="data:application/wasm;base64,"${entryAttr}></script>`;
}

/** 临时改写一个全局（fn 结束即按原描述符还原，不指望 withDom 的还原清单里恰好有它） */
async function withGlobal<T>(
  key: string,
  desc: PropertyDescriptor,
  fn: () => Promise<T>,
): Promise<T> {
  const before = Object.getOwnPropertyDescriptor(globalThis, key);
  Object.defineProperty(globalThis, key, { configurable: true, ...desc });
  try {
    return await fn();
  } finally {
    if (before) Object.defineProperty(globalThis, key, before);
    else delete (globalThis as unknown as Record<string, unknown>)[key];
  }
}

/** 在当前文档里跑一遍 boot.js（等它顶层的 await 全部落定） */
async function runBoot(): Promise<Probe> {
  const probe: Probe = {};
  const g = globalThis as unknown as Record<string, unknown>;
  g[PROBE_KEY] = probe;
  try {
    // 图标 sprite 取不到 → boot.js 交给 boot.rs 补取；这里只是不让它去连网
    await withGlobal(
      'fetch',
      { value: () => Promise.resolve({ ok: false }), writable: true },
      () => import(dataModule(BOOT_SRC)),
    );
  } finally {
    delete g[PROBE_KEY];
  }
  return probe;
}

function seedSkinCache(ctx: DomContext): void {
  const store = ctx.window.localStorage;
  store.setItem(
    'hm.skin.vars',
    JSON.stringify({
      '--hm-accent': '#3366ff',
      '--hm-base': '#f4f1ea',
      color: 'red',
      '--HM-UPPER': 'x',
      '--hm-long': 'x'.repeat(201),
      '--hm-num': 5,
    }),
  );
  store.setItem('hm.skin.meta', JSON.stringify({ base: 'light', classScheme: 'frame' }));
}

const NOT_PRIMED = { accent: '', base: null, classScheme: null };

test('R13-X2：主窗包在 import 胶水 JS 之前按 TS primeSkinFromCache 口径预写 <html>（白名单 / ≤200 字 / meta）', async () => {
  await withDom(bootTag(PROBE_GLUE), async (ctx) => {
    seedSkinCache(ctx);
    const probe = await runBoot();
    assert.deepEqual(
      probe.atImport,
      { accent: '#3366ff', base: 'light', classScheme: 'frame' },
      '胶水 JS 求值（boot.js 的 import）时 <html> 已按缓存预写：浅色用户冷启动不再先深后浅',
    );
    assert.equal(probe.init, true, '预写之后照常 init');
    const style = ctx.document.documentElement.style;
    assert.equal(style.getPropertyValue('--hm-base').trim(), '#f4f1ea');
    for (const rejected of ['color', '--HM-UPPER', '--hm-long', '--hm-num']) {
      assert.equal(
        style.getPropertyValue(rejected),
        '',
        `${rejected}：键名不合 ^--hm-[a-z0-9-]+$ / 值超 200 字 / 不是字符串，一律不写`,
      );
    }
  });
});

test('R13-X2：皮肤关闭 / 缓存损坏 / localStorage 不可用时静默跳过；悬浮层包不预写；都照常 init', async () => {
  const cases: Array<{
    name: string;
    entry?: 'overlay';
    /** 读 localStorage 即抛（存储被禁用） */
    storageThrows?: boolean;
    arrange(ctx: DomContext): void;
  }> = [
    {
      name: 'hm.skin.enabled = "false"',
      arrange(ctx) {
        seedSkinCache(ctx);
        ctx.window.localStorage.setItem('hm.skin.enabled', 'false');
      },
    },
    {
      name: '缓存不是合法 JSON',
      arrange(ctx) {
        ctx.window.localStorage.setItem('hm.skin.vars', '{"--hm-accent": "#3366ff"');
        ctx.window.localStorage.setItem('hm.skin.meta', '{"base":"light"}');
      },
    },
    {
      name: '缓存是数组',
      arrange(ctx) {
        ctx.window.localStorage.setItem('hm.skin.vars', '["--hm-accent"]');
        ctx.window.localStorage.setItem('hm.skin.meta', '{"base":"light"}');
      },
    },
    {
      name: '读 localStorage 即抛（存储被禁用）',
      storageThrows: true,
      arrange: seedSkinCache,
    },
    {
      name: '悬浮层包（data-entry="overlay"）',
      entry: 'overlay',
      arrange: seedSkinCache,
    },
  ];
  for (const c of cases) {
    await withDom(bootTag(PROBE_GLUE, c.entry), async (ctx) => {
      c.arrange(ctx);
      const probe = c.storageThrows
        ? await withGlobal(
            'localStorage',
            {
              get() {
                throw new Error('SecurityError: storage disabled');
              },
            },
            runBoot,
          )
        : await runBoot();
      assert.deepEqual(probe.atImport, NOT_PRIMED, `${c.name}：不预写`);
      assert.equal(probe.init, true, `${c.name}：照常 init`);
    });
  }
});

/** 胶水 JS 一求值就抛：代表胶水 JS / wasm 404、CSP 拦下 WebAssembly 编译、wasm 校验或实例化失败 */
const BROKEN_GLUE = `throw new Error('glue  404\\n not found');`;

type LogCall = [cmd: string, args: { payload: { level: string; message: string } }];

/** Tauri 的 `core.invoke` 桩：记下 boot.js 发的 renderer_log */
function stubTauriLog(ctx: DomContext): LogCall[] {
  const calls: LogCall[] = [];
  (ctx.window as unknown as Record<string, unknown>).__TAURI__ = {
    core: {
      invoke(cmd: string, args: LogCall[1]): Promise<void> {
        calls.push([cmd, args]);
        return Promise.resolve();
      },
    },
  };
  return calls;
}

/** 跑一遍会失败的引导（boot.js 的 console.error 不刷到门禁日志里） */
async function runFailingBoot(): Promise<Probe> {
  const error = console.error;
  console.error = (): void => undefined;
  try {
    return await runBoot();
  } finally {
    console.error = error;
  }
}

const STATIC_BANNER = (text: string, hidden: boolean): string =>
  `<div id="fatal-banner" class="fatal-banner${hidden ? ' hidden' : ''}" role="alert">` +
  `<span id="fatal-banner-text">${text}</span></div>`;

test('r13 w3-parity-fix P2-2（da22d716）：wasm 起不来时落 renderer_log 并写双语致命横幅；wasm 已挂出的横幅不覆盖', async () => {
  // ① 页面里没有横幅：照 fatal.rs ensure_banner 造一个（fixed 兜底样式），英文、中文各一句，原因折空白
  await withDom(bootTag(BROKEN_GLUE), async (ctx) => {
    const calls = stubTauriLog(ctx);
    const probe = await runFailingBoot();
    assert.equal(probe.init, undefined, '胶水 JS 没起来，init 不会被调');
    const banner = ctx.byId('fatal-banner');
    assert.equal(banner.getAttribute('role'), 'alert');
    assert.ok(
      banner.classList.contains('fatal-banner'),
      '类名同 fatal.rs（各窗口 CSS 认 .fatal-banner）',
    );
    assert.ok(!banner.classList.contains('hidden'));
    assert.equal(banner.style.getPropertyValue('position'), 'fixed', '没有对应 CSS 也看得见');
    const text = banner.textContent ?? '';
    assert.match(text, /HearthMate failed to start: glue 404 not found\. Restart the app/);
    assert.match(text, /HearthMate 界面启动失败，请重启应用/);
    assert.equal(calls.length, 1, '落一条主进程日志');
    const [cmd, args] = calls[0]!;
    assert.equal(cmd, 'renderer_log');
    assert.equal(args.payload.level, 'error');
    assert.match(args.payload.message, /^\[hm-ui\] boot: glue 404 not found/);
    // 「打开日志目录」：写完文案之后才加（没被 textContent 冲掉），点击经 open_app_dir 开应用日志目录
    const logs = ctx.byId('fatal-banner-logs');
    assert.equal(logs.parentElement, banner);
    assert.ok(logs.classList.contains('btn') && logs.classList.contains('secondary'));
    assert.match(logs.textContent ?? '', /Open logs folder/);
    assert.match(logs.textContent ?? '', /打开日志目录/);
    logs.click();
    assert.equal(calls.length, 2);
    assert.deepEqual(calls[1], ['open_app_dir', { kind: 'logs' }] as unknown);
    // 宿主拒绝（越权 / 打开失败）或桥同步抛：不抛到外面，横幅照旧、钮不重复，补一句「无法打开日志目录」（U7）
    const win = ctx.window as unknown as Record<string, unknown>;
    win.__TAURI__ = { core: { invoke: () => Promise.reject(new Error('forbidden')) } };
    logs.click();
    win.__TAURI__ = {
      core: {
        invoke: (): never => {
          throw new Error('bridge gone');
        },
      },
    };
    logs.click();
    await new Promise((resolve) => setImmediate(resolve));
    assert.ok(!banner.classList.contains('hidden'));
    assert.equal(ctx.document.querySelectorAll('#fatal-banner-logs').length, 1);
    assert.match(ctx.byId('fatal-banner-note').textContent ?? '', /无法打开日志目录/);
  });
  // ② 主窗壳 / 状态页照 index.html 渲染的隐藏静态横幅：文案写进 #fatal-banner-text，摘掉 hidden
  await withDom(STATIC_BANNER('', true) + bootTag(BROKEN_GLUE), async (ctx) => {
    stubTauriLog(ctx);
    await runFailingBoot();
    assert.equal(ctx.document.querySelectorAll('#fatal-banner').length, 1, '复用，不再造一个');
    assert.ok(!ctx.byId('fatal-banner').classList.contains('hidden'));
    assert.match(ctx.byId('fatal-banner-text').textContent ?? '', /HearthMate failed to start/);
    assert.equal(ctx.byId('fatal-banner-logs').parentElement, ctx.byId('fatal-banner'));
  });
  // ③ main() 同步段 panic：wasm 的 panic 兜底已挂出可见横幅（init 随 trap 拒绝）——只补日志、不覆盖它
  await withDom(
    STATIC_BANNER('Unexpected error: boom', false) + bootTag(BROKEN_GLUE),
    async (ctx) => {
      const calls = stubTauriLog(ctx);
      await runFailingBoot();
      assert.equal(ctx.byId('fatal-banner-text').textContent, 'Unexpected error: boom');
      assert.equal(calls.length, 1, '日志照落');
      assert.equal(
        ctx.document.getElementById('fatal-banner-logs'),
        null,
        '不往 wasm 的横幅里加钮',
      );
    },
  );
  // ④ 没有 Tauri 宿主（浏览器预览）/ 悬浮层包（宿主只对主窗放行 open-app-dir）：横幅照写，不加「打开日志目录」
  await withDom(bootTag(BROKEN_GLUE), async (ctx) => {
    await runFailingBoot();
    assert.ok(!ctx.byId('fatal-banner').classList.contains('hidden'));
    assert.equal(ctx.document.getElementById('fatal-banner-logs'), null);
    assert.equal(ctx.document.getElementById('fatal-banner-diag'), null);
  });
  await withDom(bootTag(BROKEN_GLUE, 'overlay'), async (ctx) => {
    stubTauriLog(ctx);
    await runFailingBoot();
    assert.ok(!ctx.byId('fatal-banner').classList.contains('hidden'));
    assert.equal(ctx.document.getElementById('fatal-banner-logs'), null);
    assert.equal(ctx.document.getElementById('fatal-banner-diag'), null);
  });
});

test('外部审阅 U7：打开日志目录失败时横幅给出日志路径；「导出诊断」成功给目录、失败说一句、取消不提示', async () => {
  await withDom(bootTag(BROKEN_GLUE), async (ctx) => {
    const calls: string[] = [];
    let replies: Record<string, () => unknown> = {};
    (ctx.window as unknown as Record<string, unknown>).__TAURI__ = {
      core: {
        invoke(cmd: string): unknown {
          calls.push(cmd);
          const reply = replies[cmd];
          return reply ? reply() : Promise.resolve();
        },
      },
    };
    await runFailingBoot();
    const settle = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));
    const note = (): string => ctx.document.getElementById('fatal-banner-note')?.textContent ?? '';
    const banner = ctx.byId('fatal-banner');
    const logs = ctx.byId('fatal-banner-logs');
    const diag = ctx.byId('fatal-banner-diag');
    assert.equal(diag.parentElement, banner);
    assert.equal(logs.nextElementSibling, diag, '「导出诊断」紧跟「打开日志目录」');
    assert.ok(diag.classList.contains('btn') && diag.classList.contains('secondary'));
    assert.match(diag.textContent ?? '', /Export diagnostics/);
    assert.match(diag.textContent ?? '', /导出诊断/);
    // 打开成功：不提示
    logs.click();
    await settle();
    assert.equal(ctx.document.getElementById('fatal-banner-note'), null);
    // 宿主回 { ok: false }：说明失败并给出日志路径；短句在按钮之前
    replies = {
      open_app_dir: () => Promise.resolve({ ok: false, error: 'unavailable' }),
      get_about_info: () => Promise.resolve({ logsDir: 'C:\\HM\\logs' }),
    };
    logs.click();
    await settle();
    assert.deepEqual(calls.slice(-2), ['open_app_dir', 'get_about_info']);
    assert.match(note(), /Could not open the logs folder/);
    assert.match(note(), /无法打开日志目录/);
    assert.ok(note().includes('C:\\HM\\logs'), note());
    assert.equal(ctx.byId('fatal-banner-note').nextElementSibling, logs);
    // 桥同步抛、路径也取不到：只说失败
    replies = {
      open_app_dir: (): never => {
        throw new Error('bridge gone');
      },
      get_about_info: () => Promise.reject(new Error('forbidden')),
    };
    logs.click();
    await settle();
    assert.equal(note(), 'Could not open the logs folder. 无法打开日志目录。');
    // 导出诊断：成功给落地目录；用户取消不改提示；失败 / 拒绝说一句
    const saved = { ok: true, path: 'D:\\diag\\hm-1', files: ['main.log'] };
    replies = { export_diagnostics: () => Promise.resolve(saved) };
    diag.click();
    await settle();
    assert.equal(calls[calls.length - 1], 'export_diagnostics');
    assert.ok(note().includes('D:\\diag\\hm-1') && note().includes('诊断包已导出'), note());
    replies = { export_diagnostics: () => Promise.resolve({ ok: false, error: 'cancel' }) };
    diag.click();
    await settle();
    assert.ok(note().includes('D:\\diag\\hm-1'), '取消不提示');
    replies = { export_diagnostics: () => Promise.resolve({ ok: false, error: 'write' }) };
    diag.click();
    await settle();
    assert.equal(note(), 'Could not export diagnostics. 导出诊断失败。');
    replies = { export_diagnostics: () => Promise.resolve(saved) };
    diag.click();
    await settle();
    replies = { export_diagnostics: () => Promise.reject(new Error('bridge gone')) };
    diag.click();
    await settle();
    assert.equal(note(), 'Could not export diagnostics. 导出诊断失败。');
    assert.equal(ctx.document.querySelectorAll('#fatal-banner-note').length, 1);
    assert.ok(!banner.classList.contains('hidden'));
  });
});
