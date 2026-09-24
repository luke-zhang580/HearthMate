/**
 * IR-E2-08-r1：主窗「真层叠」冒烟套件。
 *
 * 背景（独立审阅 raw/E2.md IR-E2-08）：主窗 11 个测试文件 217 个用例里，跑层叠 / 布局的用例
 * 为 0——happy-dom 从不加载 CSS，源码锁只能核「声明长什么样」。这份套件起真实 Chromium 加载
 * **已构建**的渲染层，替身 Tauri 的 IPC 面（`tauri-mock.js`），核对 5 类此前全绿门禁下也能
 * 合入的层叠回归：
 *   H-01 模态框居中 / H-02 结论条不溢出 / E2-03 表头 sticky /
 *   E2-02 条形数值列右对齐 / E2-04 页头无横向溢出
 *
 * 用户硬性要求「实现代理不跑测试/编译」，所以这份套件只由 CI 的可选作业
 * （`.github/workflows/cascade-smoke.yml`）或人工本机执行，不在本仓库任何 `npm test` /
 * `cargo test` 门禁路径上，也不需要实现代理跑它来验证自己的改动。
 *
 * 用法：`node scripts/cascade-smoke/run.mjs`（需要先 `npm run build && npm run stage:tauri`
 * 产出 `dist/tauri`，并安装 `playwright-core` + Chromium，见工作流文件）。
 * 退出码：任一断言未过 → 1（工作流用 `continue-on-error: true` 兜底，见其头注释）。
 */
/* global document, getComputedStyle -- page.evaluate 的回调被 Playwright 序列化后在浏览器页面里执行，用的是页面全局（本文件其余部分是 Node） */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startServer } from './server.mjs';
import { launch, openScenario, settle } from './harness.mjs';
import { scenario as buildScenario } from './scenarios.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const DIST = path.join(REPO_ROOT, 'dist/tauri');
const OUT_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), 'out');

if (!fs.existsSync(path.join(DIST, 'renderer', 'index.html'))) {
  console.error(
    `[cascade-smoke] ${path.join(DIST, 'renderer/index.html')} 不存在——先跑 ` +
      '"npm run build && npm run stage:tauri" 产出前端产物',
  );
  process.exit(2);
}

async function withPage(browser, origin, name, opts, run) {
  const sc = buildScenario(name, { repoRoot: REPO_ROOT, lang: opts.lang || 'zh-CN' });
  const { page } = await openScenario(browser, {
    origin,
    scenario: sc,
    viewport: opts.viewport ?? { width: 1280, height: 800 },
    colorScheme: opts.theme === 'light' ? 'light' : 'dark',
  });
  try {
    return await run(page);
  } finally {
    await page.close();
  }
}

async function gotoTab(page, tab) {
  await page.locator(`.nav-btn[data-tab="${tab}"]`).click();
  await settle(page, 400);
}

const checks = [
  {
    id: 'IR-H-01',
    title: '模态框居中（点侧栏版本号弹「关于」，dialog 不贴左上角）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'modal',
        { viewport: { width: 1280, height: 800 } },
        async (page) => {
          await page.locator('#version').click();
          await settle(page, 200);
          const r = await page.evaluate(() => {
            const d = document.getElementById('hm-info');
            const rect = d.getBoundingClientRect();
            return {
              x: rect.x,
              y: rect.y,
              w: rect.width,
              margin: getComputedStyle(d).margin,
              open: d.open,
            };
          });
          const expectX = (1280 - r.w) / 2;
          const pass = r.open && r.y > 0 && Math.abs(r.x - expectX) <= 24;
          return { pass, detail: r, expect: `open && y>0 && x≈${expectX.toFixed(0)}` };
        },
      );
    },
  },
  {
    id: 'IR-H-02',
    title: '结论条不溢出（状态页长错误原因，图标 + 文案同一行、不越出卡片）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'logconfig-error',
        { viewport: { width: 1000, height: 700 } },
        async (page) => {
          const r = await page.evaluate(() => {
            const hero = document.querySelector('.status-hero').getBoundingClientRect();
            const ic = document.querySelector('.status-hero > .ic').getBoundingClientRect();
            const lead = document.getElementById('status-hero-lead').getBoundingClientRect();
            return {
              heroRight: hero.right,
              leadRight: lead.right,
              icTop: ic.top,
              leadTop: lead.top,
            };
          });
          const pass = r.leadRight <= r.heroRight + 1 && Math.abs(r.icTop - r.leadTop) <= 4;
          return { pass, detail: r, expect: 'leadRight<=heroRight && icTop≈leadTop（同一行）' };
        },
      );
    },
  },
  {
    id: 'IR-E2-03',
    title: '战绩表表头 sticky（滚动 #content 后表头仍可见，不随行滚走）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'matches-table',
        { viewport: { width: 1280, height: 900 } },
        async (page) => {
          await gotoTab(page, 'matches');
          await page.evaluate(() => {
            document.getElementById('content').scrollTop = 1500;
          });
          await settle(page, 200);
          const r = await page.evaluate(() => {
            const th = document.querySelector('#matches-table th');
            const pageHead = document.querySelector('#tab-matches .page-head');
            return {
              thTop: th ? th.getBoundingClientRect().top : null,
              pageHeadBottom: pageHead ? pageHead.getBoundingClientRect().bottom : 0,
              scrollTop: document.getElementById('content').scrollTop,
            };
          });
          const pass =
            r.scrollTop > 0 &&
            r.thTop !== null &&
            r.thTop >= -1 &&
            r.thTop <= r.pageHeadBottom + 120;
          return {
            pass,
            detail: r,
            expect: `scrollTop>0 && 0<=thTop<=pageHeadBottom(${r.pageHeadBottom})+120（IR-E2-03：现状 thTop 会滚成深负数）`,
          };
        },
      );
    },
  },
  {
    id: 'IR-E2-02',
    title: '条形统计数值列右对齐（战绩页「按职业」桶，胜负/胜率贴列右缘）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'matches-table',
        { viewport: { width: 1280, height: 900 } },
        async (page) => {
          await gotoTab(page, 'matches');
          await settle(page, 300);
          const r = await page.evaluate(() => {
            const rows = [...document.querySelectorAll('#stats-by-class .bar-row')];
            return rows.slice(0, 5).map((row) => {
              const el = row.querySelector('.bar-text');
              const box = el.getBoundingClientRect();
              const range = document.createRange();
              range.selectNodeContents(el);
              const textBox = range.getBoundingClientRect();
              return {
                text: el.textContent,
                boxRight: box.right,
                textRight: textBox.right,
                gap: box.right - textBox.right,
              };
            });
          });
          const pass = r.length > 0 && r.every((row) => row.gap <= 2);
          return { pass, detail: r, expect: '每行 .bar-text 的文字右缘 == 列右缘（gap<=2px）' };
        },
      );
    },
  },
  {
    id: 'IR-E2-04',
    title: '页头无横向溢出（英文长导出路径不撑出 #content 横向滚动条）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'matches-export',
        { viewport: { width: 1000, height: 700 }, lang: 'en-US' },
        async (page) => {
          await gotoTab(page, 'matches');
          await page.locator('#btn-export-csv').click();
          await page.waitForFunction(() => {
            const msg = document.getElementById('matches-io-msg');
            return !!msg && msg.textContent && msg.textContent.trim().length > 0;
          });
          await settle(page, 200);
          const r = await page.evaluate(() => {
            const tools = document.querySelector('#tab-matches .page-tools');
            const content = document.getElementById('content');
            return {
              toolsScroll: tools.scrollWidth,
              toolsClient: tools.clientWidth,
              contentScroll: content.scrollWidth,
              contentClient: content.clientWidth,
            };
          });
          const pass = r.contentScroll <= r.contentClient + 1;
          return { pass, detail: r, expect: 'contentScroll<=contentClient（#content 无横向溢出）' };
        },
      );
    },
  },
];

async function main() {
  fs.rmSync(OUT_DIR, { recursive: true, force: true });
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const { server, origin } = await startServer({ root: DIST });
  const browser = await launch();
  const results = [];
  try {
    for (const check of checks) {
      let outcome;
      try {
        outcome = await check.run(browser, origin);
      } catch (err) {
        outcome = { pass: false, detail: { error: String(err && err.stack ? err.stack : err) } };
      }
      results.push({ id: check.id, title: check.title, ...outcome });
    }
  } finally {
    await browser.close();
    server.close();
  }

  fs.writeFileSync(path.join(OUT_DIR, 'summary.json'), JSON.stringify(results, null, 2));
  let bad = 0;
  for (const r of results) {
    const mark = r.pass ? 'PASS' : 'FAIL';
    if (!r.pass) bad += 1;
    console.log(`[${mark}] ${r.id} ${r.title}`);
    console.log(`       期望: ${r.expect ?? ''}`);
    console.log(`       实测: ${JSON.stringify(r.detail)}`);
  }
  console.log(`\ncascade-smoke: ${results.length - bad}/${results.length} passed`);
  if (bad > 0) process.exitCode = 1;
}

await main();
