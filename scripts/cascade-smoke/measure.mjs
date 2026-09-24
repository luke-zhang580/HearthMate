/**
 * IR-E2-08-r1：单场景量取（调试/复现用，`run.mjs` 内部按同样的原语跑全部断言）。
 *
 * 用法（对齐审阅期间 `measure.mjs` 的调用形状，见独立审阅 raw/H.md、raw/E2.md 的复现命令）：
 *   node scripts/cascade-smoke/measure.mjs <scenario> <lang> <w> <h> <theme> '<js 表达式>' [actions]
 * scenario ∈ modal | logconfig-error | matches-table | matches-bg | matches-export
 *   | status-ok | status-err-many | arena-ladder
 * actions：用 `;;` 分隔的一串 `click::<selector>` / `eval::<js>`，开页后依次执行
 *
 * 例（IR-H-01，关于弹窗应居中）：
 *   node scripts/cascade-smoke/measure.mjs modal zh-CN 1280 800 dark \
 *     "(()=>{const d=document.getElementById('hm-info');const r=d.getBoundingClientRect();return {x:r.x,y:r.y,margin:getComputedStyle(d).margin}})()" \
 *     "click::#version"
 */
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startServer } from './server.mjs';
import { launch, openScenario, settle } from './harness.mjs';
import { scenario as buildScenario } from './scenarios.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

const [name, lang, w, h, theme = 'dark', expr, actions = ''] = process.argv.slice(2);
if (!name || !expr) {
  console.error("用法: node measure.mjs <scenario> <lang> <w> <h> <theme> '<js 表达式>' [actions]");
  process.exit(2);
}

const { server, origin } = await startServer({ root: path.join(REPO_ROOT, 'dist/tauri') });
const browser = await launch();
try {
  const sc = buildScenario(name, { repoRoot: REPO_ROOT, lang });
  const { page } = await openScenario(browser, {
    origin,
    scenario: sc,
    viewport: { width: Number(w) || 1280, height: Number(h) || 800 },
    colorScheme: theme === 'light' ? 'light' : 'dark',
  });
  for (const a of actions.split(';;').filter(Boolean)) {
    const [kind, sel] = a.split('::');
    if (kind === 'click') await page.locator(sel).first().click();
    if (kind === 'eval') await page.evaluate(sel);
    await page.waitForTimeout(300);
  }
  await settle(page, 150);
  const res = await page.evaluate(expr);
  console.log(JSON.stringify(res, null, 1));
} finally {
  await browser.close();
  server.close();
}
