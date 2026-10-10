/* global process, console, URL, URLSearchParams, document, window, MutationObserver -- 本文件是 Node 脚本；addInitScript / page.evaluate 的回调被 Playwright 序列化后在浏览器页面里执行，用的是页面全局 */
/**
 * hm-ui PoC 实测驱动（r7-wasm0b）：
 *   1. 量 `dist/` 里 .wasm / .js 的原始、gzip -9、brotli -11 体积（只作参考：gzip 列是 Node zlib level 9，与门禁口径
 *      GNU gzip -9 -n 可能差几十字节；体积门禁 = `node scripts/check-ui-size.mjs`，上限在 `crates/hm-ui/size-budget.json`，
 *      R12-X1 起本脚本不再自带预算——原先的「两包合计 ≤ 600 KB」是拆包前的台账口径，已作废）；
 *   2. 起本地静态服务（.wasm 以 application/wasm 发出，走 instantiateStreaming）+ Chromium，
 *      逐个场景（page × mode）打开 trunk 产物，等 `#hm-perf[data-state="done"]`，读帧耗时统计；
 *   3. 页面外挂一个 MutationObserver，只在 `data-state="running"` 期间数 DOM 变更记录（不含 #hm-perf 自身），
 *      给出「每帧 DOM 变更数」（台账 §5.1 批 4 的对照指标）。
 *
 * 前置：**测量包**产出 crates/hm-ui/dist——`node scripts/build-ui.mjs --measure --force`（或 `cargo xtask build-ui
 *   --measure --force`，即 trunk `--release --features replay`，见 README.md「测量包（W10）」）。回放驱动、状态页 PoC 与
 *   `#hm-perf` 打点在 cargo feature `replay` 后面，出货包里没有，拿出货包量会一直等到超时；测量包的体积列不作数。
 * playwright-core：先按包名解析；本机没装进仓库 node_modules 时用
 *   HM_PLAYWRIGHT_CORE=<审阅工具>/D2/node_modules/playwright-core（审阅归档里的 hm-review-shots，仓库外；目录或 index.mjs 均可，
 *   与 scripts/cascade-smoke 同为 1.61.1）。Chromium：HM_CHROMIUM=<可执行文件>，缺省按 playwright 注册表找。
 *
 * 用法：node crates/hm-ui/tools/measure.mjs [--dist <dir>] [--pages overlay,status]
 *         [--modes fine,json,rebuild] [--frames 600] [--warmup 30] [--interval 16] [--runs 3]
 *         [--out <结果.json>] [--sizes-only] [--timeout-ms <毫秒>]
 * 退出码：0 全部场景完成；1 有场景超时 / 出错；2 参数或环境问题。体积不判定（见第 1 条）。
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CRATE_DIR = path.resolve(HERE, '..');

function parseArgs(argv) {
  const opts = {
    dist: path.join(CRATE_DIR, 'dist'),
    pages: ['overlay', 'status'],
    modes: ['fine', 'json', 'rebuild'],
    frames: 600,
    warmup: 30,
    interval: 16,
    runs: 1,
    out: '',
    sizesOnly: false,
    timeoutMs: 0,
  };
  const list = (v) => v.split(',').filter(Boolean);
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    const value = () => {
      i += 1;
      return argv[i] ?? '';
    };
    if (flag === '--dist') opts.dist = path.resolve(value());
    else if (flag === '--pages') opts.pages = list(value());
    else if (flag === '--modes') opts.modes = list(value());
    else if (flag === '--frames') opts.frames = Number(value());
    else if (flag === '--warmup') opts.warmup = Number(value());
    else if (flag === '--interval') opts.interval = Number(value());
    else if (flag === '--runs') opts.runs = Number(value());
    else if (flag === '--out') opts.out = path.resolve(value());
    else if (flag === '--timeout-ms') opts.timeoutMs = Number(value());
    else if (flag === '--sizes-only') opts.sizesOnly = true;
    else {
      console.error(`[hm-ui measure] 未知参数 ${flag}`);
      process.exit(2);
    }
  }
  return opts;
}

function sizeReport(dist) {
  const rows = [];
  for (const name of fs.readdirSync(dist).sort()) {
    if (!/\.(wasm|js)$/.test(name)) continue;
    const buf = fs.readFileSync(path.join(dist, name));
    rows.push({
      file: name,
      raw: buf.length,
      gzip: zlib.gzipSync(buf, { level: 9 }).length,
      brotli: zlib.brotliCompressSync(buf, {
        params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
      }).length,
    });
  }
  const wasm = rows.filter((r) => r.file.endsWith('.wasm'));
  const wasmGzip = wasm.reduce((sum, r) => sum + r.gzip, 0);
  return { rows, wasmGzip };
}

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.ndjson': 'application/x-ndjson; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.wasm': 'application/wasm',
  '.png': 'image/png',
};

function startServer(root) {
  const base = path.resolve(root);
  const server = http.createServer((req, res) => {
    const url = new URL(req.url ?? '/', 'http://localhost');
    const rel = decodeURIComponent(url.pathname).replace(/^\/+/, '') || 'index.html';
    const file = path.resolve(base, rel);
    if (file !== base && !file.startsWith(base + path.sep)) {
      res.writeHead(403).end();
      return;
    }
    fs.readFile(file, (err, data) => {
      if (err) {
        res.writeHead(404, { 'content-type': 'text/plain' }).end(`not found: ${rel}`);
        return;
      }
      res.writeHead(200, {
        'content-type': MIME[path.extname(file)] ?? 'application/octet-stream',
        'cache-control': 'no-store',
      });
      res.end(data);
    });
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      resolve({ server, origin: `http://127.0.0.1:${server.address().port}` });
    });
  });
}

async function loadChromium() {
  let spec = process.env.HM_PLAYWRIGHT_CORE;
  try {
    if (spec) {
      if (fs.statSync(spec).isDirectory()) spec = path.join(spec, 'index.mjs');
      const mod = await import(pathToFileURL(spec).href);
      return mod.chromium ?? mod.default?.chromium;
    }
    const mod = await import('playwright-core');
    return mod.chromium ?? mod.default?.chromium;
  } catch (err) {
    console.error(
      `[hm-ui measure] 加载 playwright-core 失败（${err instanceof Error ? err.message : err}）；` +
        '设 HM_PLAYWRIGHT_CORE 指向已安装的 playwright-core 目录',
    );
    process.exit(2);
  }
}

/** 页面里执行：只在 running 期间数 DOM 变更记录（排除 #hm-perf 自身的打点写入） */
function installMutationCounter() {
  const counter = { records: 0 };
  window.__HM_MUT__ = counter;
  const observer = new MutationObserver((list) => {
    const perf = document.getElementById('hm-perf');
    if (!perf || perf.dataset.state !== 'running') return;
    for (const rec of list) {
      if (!perf.contains(rec.target)) counter.records += 1;
    }
  });
  observer.observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    characterData: true,
  });
}

async function runScenario(browser, origin, page, mode, opts) {
  const context = await browser.newContext({
    viewport: { width: 1280, height: 800 },
    deviceScaleFactor: 1,
    colorScheme: 'dark',
    locale: 'zh-CN',
    reducedMotion: 'reduce',
  });
  const tab = await context.newPage();
  const errors = [];
  tab.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning')
      errors.push(`[console.${m.type()}] ${m.text()}`);
  });
  tab.on('pageerror', (e) => errors.push(`[pageerror] ${e.message}`));
  tab.on('response', (r) => {
    if (r.status() >= 400) errors.push(`[http ${r.status()}] ${r.url()}`);
  });
  await tab.addInitScript(installMutationCounter);
  const query = new URLSearchParams({
    page,
    mode,
    frames: String(opts.frames),
    warmup: String(opts.warmup),
    interval: String(opts.interval),
  });
  const timeout = opts.timeoutMs || (opts.frames + opts.warmup) * opts.interval * 4 + 30000;
  try {
    await tab.goto(`${origin}/index.html?${query}`, { waitUntil: 'load' });
    await tab.waitForSelector('#hm-perf[data-state="done"]', { state: 'attached', timeout });
    const result = await tab.evaluate(() => {
      const node = document.getElementById('hm-perf');
      return {
        summary: JSON.parse(node?.textContent || '{}'),
        mutations: window.__HM_MUT__?.records ?? null,
        boot: window.__HM_BOOT__ ?? null,
        rows: document.querySelectorAll('#deck-body .row').length,
      };
    });
    const frames = result.summary.frames || 0;
    return {
      page,
      mode,
      ok: true,
      ...result,
      mutationsPerFrame: frames && result.mutations !== null ? result.mutations / frames : null,
      errors,
    };
  } catch (err) {
    const state = await tab
      .evaluate(() => {
        const node = document.getElementById('hm-perf');
        return node ? { ...node.dataset } : null;
      })
      .catch(() => null);
    return { page, mode, ok: false, error: String(err), perfNode: state, errors };
  } finally {
    await context.close();
  }
}

const fmt = (v) => (typeof v === 'number' ? v.toFixed(3) : '-');
const kb = (n) => `${(n / 1024).toFixed(1)} KB`;

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (!fs.existsSync(path.join(opts.dist, 'index.html'))) {
    console.error(
      `[hm-ui measure] ${opts.dist}/index.html 不存在——先在 crates/hm-ui 下 trunk build --release`,
    );
    process.exit(2);
  }
  const sizes = sizeReport(opts.dist);
  console.log('== 体积（dist/*.wasm, *.js）==');
  for (const r of sizes.rows) {
    console.log(
      `${r.file.padEnd(44)} raw ${kb(r.raw).padStart(10)}  gzip ${kb(r.gzip).padStart(10)}  br ${kb(r.brotli).padStart(10)}`,
    );
  }
  console.log(
    `wasm gzip 合计 ${kb(sizes.wasmGzip)}（zlib level 9，两包相加，只作参考；分包门禁：node scripts/check-ui-size.mjs，` +
      '上限见 crates/hm-ui/size-budget.json）',
  );
  const report = { generatedAt: new Date().toISOString(), options: opts, sizes, scenarios: [] };
  let failed = 0;
  if (!opts.sizesOnly) {
    const chromium = await loadChromium();
    const launchOpts = { headless: true, args: ['--font-render-hinting=none', '--disable-gpu'] };
    if (process.env.HM_CHROMIUM) launchOpts.executablePath = process.env.HM_CHROMIUM;
    const { server, origin } = await startServer(opts.dist);
    const browser = await chromium.launch(launchOpts);
    try {
      for (let run = 1; run <= opts.runs; run += 1) {
        for (const page of opts.pages) {
          for (const mode of opts.modes) {
            const r = await runScenario(browser, origin, page, mode, opts);
            report.scenarios.push({ run, ...r });
            if (!r.ok) failed += 1;
          }
        }
      }
    } finally {
      await browser.close();
      server.close();
    }
    console.log('\n== 帧耗时（毫秒；apply = 写信号到 DOM 写完，layout = 其后强制样式/布局）==');
    console.log(
      'run page     mode     frames  avg     p50     p95     max     layoutAvg mut/frame rows bootMs',
    );
    for (const s of report.scenarios) {
      if (!s.ok) {
        console.log(
          `${String(s.run).padEnd(3)} ${s.page.padEnd(8)} ${s.mode.padEnd(8)} 失败：${s.error}`,
        );
        continue;
      }
      const a = s.summary.applyMs ?? {};
      const l = s.summary.layoutMs ?? {};
      console.log(
        [
          String(s.run).padEnd(3),
          s.page.padEnd(8),
          s.mode.padEnd(8),
          String(s.summary.frames).padEnd(7),
          fmt(a.avg).padEnd(7),
          fmt(a.p50).padEnd(7),
          fmt(a.p95).padEnd(7),
          fmt(a.max).padEnd(7),
          fmt(l.avg).padEnd(9),
          fmt(s.mutationsPerFrame).padEnd(9),
          String(s.rows).padEnd(4),
          fmt(s.boot?.initMs),
        ].join(' '),
      );
      for (const e of s.errors) console.log(`    ${e}`);
    }
  }
  if (opts.out) {
    fs.writeFileSync(opts.out, `${JSON.stringify(report, null, 2)}\n`);
    console.log(`\n结果已写入 ${opts.out}`);
  }
  process.exit(failed ? 1 : 0);
}

await main();
