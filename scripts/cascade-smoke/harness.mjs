/**
 * IR-E2-08-r1：Playwright 驱动的公共部分（起浏览器、按场景开页、等渲染稳定）。
 * 结构对齐审阅期间的 `measure.mjs`/`harness.mjs`（审阅归档里的截图工具目录 `hm-review-shots/D2/`，仓库外），
 * 不逐字复制：本仓库版本去掉了审阅专用的字体替身与截图直方图，只留冒烟套件需要的最小面。
 */
/* global document, requestAnimationFrame -- page.evaluate 的回调被 Playwright 序列化后在浏览器页面里执行，用的是页面全局（本文件其余部分是 Node） */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { MAIN_PAGES, OVERLAY_PAGE, mainBuild, smokeMainBuild } from '../lib/mainWindow.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const MOCK_JS = fs.readFileSync(path.join(HERE, 'tauri-mock.js'), 'utf8');

/**
 * 本次开哪个主窗（r13 w3-switch）：`--main ts|wasm` 或环境变量 `HM_SMOKE_MAIN` 优先，缺省跟
 * tauri.conf.json 的主窗 url 走（出货的那个，现为 WASM 主窗 `index.html`）。TS 主窗本波仍随 stage 产出，
 * `--main ts` 供对照；悬浮层 / 独立面板窗始终是 TS 的 `renderer/overlay.html`。
 */
export const MAIN_BUILD = smokeMainBuild(
  process.argv.slice(2),
  process.env,
  mainBuild(path.resolve(HERE, '..', '..')),
);
/** 主窗页（相对 dist/tauri）。 */
export const MAIN_PAGE = MAIN_PAGES[MAIN_BUILD];

export async function launch() {
  // 不钉具体 revision 路径：CI 步骤用同一个 playwright-core 版本装的 chromium，
  // 让库自己按已安装的 registry 找可执行文件；HM_CHROMIUM 留给本机手动指定调试用。
  const opts = { headless: true, args: ['--font-render-hinting=none', '--disable-gpu'] };
  if (process.env.HM_CHROMIUM) opts.executablePath = process.env.HM_CHROMIUM;
  return chromium.launch(opts);
}

/**
 * 按场景开页。
 * opts: { origin, scenario, viewport, colorScheme, page?, query? }
 *   page：'index'（主窗，缺省；页面路径见 {@link MAIN_PAGE}）或 'overlay'（悬浮层 / 独立面板窗，
 *   IR2 r7-overlay 起，`renderer/overlay.html`）；
 *   query：独立面板窗用 'panel=deck' 之类（入口在 import 期读 location.search）。
 */
export async function openScenario(browser, opts) {
  const { origin, scenario } = opts;
  const context = await browser.newContext({
    viewport: opts.viewport ?? { width: 1280, height: 800 },
    colorScheme: opts.colorScheme ?? 'dark',
    locale: scenario.state?.lang ?? 'zh-CN',
    timezoneId: 'Asia/Shanghai',
    reducedMotion: 'reduce',
  });
  const page = await context.newPage();
  const logs = [];
  page.on('console', (m) => {
    const type = m.type();
    if (type === 'error' || type === 'warning') logs.push(`[console.${type}] ${m.text()}`);
  });
  page.on('pageerror', (e) => logs.push(`[pageerror] ${e.message}`));
  await page.addInitScript({ content: `window.__HM_SCENARIO__ = ${JSON.stringify(scenario)};` });
  await page.addInitScript({ content: MOCK_JS });
  const html = opts.page === 'overlay' ? OVERLAY_PAGE : MAIN_PAGE;
  const qs = opts.query ? `?${opts.query}` : '';
  await page.goto(`${origin}/${html}${qs}`, { waitUntil: 'load' });
  await settle(page);
  return { page, context, logs };
}

/** 等渲染稳定：rAF 两拍 + 字体加载 + 短等（真实布局需要真实一帧，happy-dom 测不到这一层） */
export async function settle(page, ms = 250) {
  await page.evaluate(async () => {
    await document.fonts?.ready;
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  });
  await page.waitForTimeout(ms);
}
