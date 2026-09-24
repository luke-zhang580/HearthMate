/**
 * IR-E2-08-r1：主窗「真层叠」冒烟套件。
 *
 * 背景（独立审阅 raw/E2.md IR-E2-08）：主窗 11 个测试文件 217 个用例里，跑层叠 / 布局的用例
 * 为 0——happy-dom 从不加载 CSS，源码锁只能核「声明长什么样」。这份套件起真实 Chromium 加载
 * **已构建**的渲染层，替身 Tauri 的 IPC 面（`tauri-mock.js`），核对 5 类此前全绿门禁下也能
 * 合入的层叠回归：
 *   H-01 模态框居中 / H-02 结论条不溢出 / E2-03 表头 sticky /
 *   E2-02 条形数值列右对齐 / E2-04 页头无横向溢出
 * 另有悬浮层（overlay.html / 独立面板窗）的几何互避五条（IR2 r7-overlay）：
 *   IR2-F-02 对手手牌标记不压盖 / F-03 奥秘浮窗不压我方面板 / F-04 留牌评分格不压面板 /
 *   F-05 我方面板缺省落位让开结束回合 / F-06 独立卡组窗不放大、头部不胀
 *
 * 用户硬性要求「实现代理不跑测试/编译」，所以这份套件只由 CI 的可选作业
 * （`.github/workflows/cascade-smoke.yml`）或人工本机执行，不在本仓库任何 `npm test` /
 * `cargo test` 门禁路径上，也不需要实现代理跑它来验证自己的改动。
 *
 * 用法：`node scripts/cascade-smoke/run.mjs`（需要先 `npm run build && npm run stage:tauri`
 * 产出 `dist/tauri`，并安装 `playwright-core` + Chromium，见工作流文件）；
 * 跑完 `node scripts/cascade-smoke/summarize.mjs` 把 `out/summary.json` 汇总成 PASS / FAIL 表。
 * 退出码：任一断言未过 → 1。工作流里本步是 step 级 continue-on-error，失败由 summarize.mjs
 * 写进作业摘要与 ::error 注解（IR-E2-08-r2：此前作业级兜底让失败在 PR 上显示成绿）。
 *
 * IR-E2-03 的判据（IR-E2-08-r2 / R5-X1）：两张长表（战绩表、战棋英雄表）× 1000×700 / 1000×2600，
 * 未滚动与滚动后（表顶刚滚过页头 12px、滚进表内约一半）各量一次——表头始终在页头底之下、
 * 不压首行，滚动后吸在页头正下方且在最上层；820×600（页头不粘顶一档）只量未滚动。
 * 旧判据只要求滚动后 `th.top >= -1`：吸在 0（被 56px 页头盖住）或恒定下推压行都判过。
 */
/* global document, getComputedStyle, window -- page.evaluate 的回调被 Playwright 序列化后在浏览器页面里执行，用的是页面全局（本文件其余部分是 Node） */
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
  const sc = buildScenario(name, {
    repoRoot: REPO_ROOT,
    lang: opts.lang || 'zh-CN',
    settings: opts.settings,
  });
  const { page } = await openScenario(browser, {
    origin,
    scenario: sc,
    viewport: opts.viewport ?? { width: 1280, height: 800 },
    colorScheme: opts.theme === 'light' ? 'light' : 'dark',
    page: opts.page,
    query: opts.query,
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

/**
 * IR-E2-03 / R5-X1：两张长表 × 视口 × 滚动状态。
 * 1000×700（出厂窗口）与 1000×2600（验收复现用的高视口）三态全测；820×600 的 #content ≤640，
 * 页头本身不粘顶、表头也不吸顶（main.css 同档容器查询），只测「未滚动时不压首行」。
 */
const STICKY_TABLES = [
  { scenario: 'matches-table', table: '#matches-table', ready: '#matches-body tr.match-row' },
  {
    scenario: 'matches-bg',
    table: '#matches-bg-heroes',
    ready: '#matches-bg-heroes-body tr[data-card-id]',
  },
];
const STICKY_VIEWPORTS = [
  { viewport: { width: 1000, height: 700 }, states: ['top', 'shallow', 'deep'] },
  { viewport: { width: 1000, height: 2600 }, states: ['top', 'shallow', 'deep'] },
  { viewport: { width: 820, height: 600 }, states: ['top'] },
];

/** 读当前滚动位置下表头 / 页头 / 行的几何（回调在页面里执行） */
function readSticky(page, table) {
  return page.evaluate((sel) => {
    const content = document.getElementById('content');
    const tbl = document.querySelector(sel);
    const th = tbl && tbl.querySelector('thead th');
    const rows = tbl ? [...tbl.querySelectorAll('tbody tr')] : [];
    const head = document.querySelector('#tab-matches .page-head');
    if (!content || !tbl || !th || !rows.length || !head)
      return { missing: { table: !!tbl, th: !!th, rows: rows.length, head: !!head } };
    const t = th.getBoundingClientRect();
    const tb = tbl.getBoundingClientRect();
    const h = head.getBoundingClientRect();
    const firstRowTop = rows[0].getBoundingClientRect().top;
    // 表头下方第一条完整可见的行（滚进表内以后「首行」指它，不是早已滚出视口的第 1 行）
    const below = rows.map((r) => r.getBoundingClientRect().top).find((y) => y >= t.bottom - 1);
    const inView = t.top >= 0 && t.bottom <= window.innerHeight;
    const hit = inView
      ? document.elementFromPoint(t.left + Math.min(t.width / 2, 24), t.top + t.height / 2)
      : null;
    return {
      scrollTop: content.scrollTop,
      headBottom: h.bottom,
      headPosition: getComputedStyle(head).position,
      thTop: t.top,
      thBottom: t.bottom,
      tableTop: tb.top,
      tableHeight: tb.height,
      firstRowTop,
      firstVisibleRowTop: below ?? null,
      thOnTop: !!hit && tbl.contains(hit) && !!hit.closest('thead'),
    };
  }, table);
}

/** 把 #content 滚到「表顶 = 页头底 - offset」处；返回滚动后的实测 */
async function scrollTableUnderHead(page, table, offsetOf) {
  const before = await readSticky(page, table);
  if (before.missing) return before;
  const offset = offsetOf(before);
  const scrollTo = async (y) => {
    await page.evaluate((v) => {
      document.getElementById('content').scrollTop = v;
    }, y);
    await settle(page, 200);
    return readSticky(page, table);
  };
  // 页头在 #content 顶部时与吸顶后的位置不同（未滚动时它下面还压着一段，滚动后贴到视口顶），
  // 所以按滚动前量到的页头底算一次目标后，再按滚动后实测的页头底校正一次
  let target = before.scrollTop + (before.tableTop - before.headBottom) + offset;
  let after = await scrollTo(target);
  if (Math.abs(after.tableTop - (after.headBottom - offset)) > 1) {
    target = after.scrollTop + (after.tableTop - after.headBottom) + offset;
    after = await scrollTo(target);
  }
  // 滚动被夹住（页面不够长）时几何前提不成立：记下来判失败，别让它静默通过
  return { ...after, wantTableTop: after.headBottom - offset, targetScrollTop: target };
}

/** 一个滚动状态的量取 + 判定 */
async function stickyState(page, table, state) {
  let m;
  if (state === 'top') {
    await page.evaluate(() => {
      document.getElementById('content').scrollTop = 0;
    });
    await settle(page, 200);
    m = await readSticky(page, table);
  } else if (state === 'shallow') {
    m = await scrollTableUnderHead(page, table, () => 12);
  } else {
    m = await scrollTableUnderHead(page, table, (b) =>
      Math.max(40, Math.min(600, Math.floor((b.tableHeight - (b.thBottom - b.thTop)) / 2))),
    );
  }
  if (m.missing) return { state, pass: false, ...m };
  const reasons = [];
  if (m.thTop < m.headBottom - 1) reasons.push('表头钻到页头底下（thTop < 页头底）');
  if (state === 'top') {
    if (!(m.thTop < m.firstRowTop)) reasons.push('表头压在首行上（thTop >= 首行.top）');
    if (m.thBottom > m.firstRowTop + 2) reasons.push('表头下缘盖住首行');
  } else {
    if (m.wantTableTop !== undefined && Math.abs(m.tableTop - m.wantTableTop) > 2)
      reasons.push(
        `滚动被夹住（表顶 ${m.tableTop.toFixed(1)}，应为 ${m.wantTableTop.toFixed(1)}）`,
      );
    if (Math.abs(m.thTop - m.headBottom) > 1)
      reasons.push('没有吸在页头正下方（|thTop-页头底|>1）');
    if (!m.thOnTop) reasons.push('表头中点被别的元素盖住');
    if (state === 'shallow' && !(m.thTop < m.firstRowTop)) reasons.push('表头压在首行上');
    if (state === 'deep' && !(m.firstVisibleRowTop !== null && m.thTop < m.firstVisibleRowTop))
      reasons.push('表头下方找不到完整可见的行');
  }
  return { state, pass: reasons.length === 0, reasons, ...m };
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
    title:
      '表头 sticky（R5-X1：战绩表 / 战棋英雄表，滚动前后表头都在页头之下且不压首行，滚动后吸在页头正下方）',
    async run(browser, origin) {
      const detail = [];
      for (const { scenario, table, ready } of STICKY_TABLES) {
        for (const { viewport, states } of STICKY_VIEWPORTS) {
          const rows = await withPage(browser, origin, scenario, { viewport }, async (page) => {
            await gotoTab(page, 'matches');
            await page.waitForFunction((sel) => !!document.querySelector(sel), ready, {
              timeout: 10_000,
            });
            await settle(page, 200);
            const out = [];
            for (const state of states) out.push(await stickyState(page, table, state));
            return out;
          });
          for (const r of rows)
            detail.push({ table, viewport: `${viewport.width}x${viewport.height}`, ...r });
        }
      }
      return {
        pass: detail.length > 0 && detail.every((d) => d.pass),
        detail,
        expect:
          'top：thTop>=页头底-1 且 thTop<首行.top 且 thBottom<=首行.top+2（R5-X1 现状 thTop 比首行低 25px）；' +
          'shallow（表顶滚到页头底上方 12px）：|thTop-页头底|<=1 且 thTop<首行.top 且表头在最上层；' +
          'deep（滚进表内约一半）：|thTop-页头底|<=1 且表头在最上层 且表头下方第一条完整可见行在它之下；' +
          '820 宽（页头不粘顶一档）只测 top',
      };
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
              // 数字后面紧跟 .shape::after 的趋势标记（规范：8px 宽、间距 2px），Range 量不到伪元素，
              // 列右缘要先扣掉它才是「数字文字」应贴齐的位置
              const pseudo = getComputedStyle(el, '::after');
              const hasMark = pseudo.content !== 'none' && pseudo.content !== 'normal';
              const mark = hasMark
                ? (parseFloat(pseudo.width) || 0) +
                  (parseFloat(getComputedStyle(el).columnGap) || 0)
                : 0;
              return {
                text: el.textContent,
                boxRight: box.right,
                markWidth: mark,
                textRight: textBox.right,
                gap: box.right - mark - textBox.right,
              };
            });
          });
          const pass = r.length > 0 && r.every((row) => row.gap <= 2);
          return {
            pass,
            detail: r,
            expect: '每行 .bar-text 的文字右缘 == 列右缘减去 ::after 趋势标记（gap<=2px）',
          };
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

/* ───────────── IR2 r7-overlay：悬浮层几何（happy-dom 量不了的真实排版） ─────────────
   五条 P2 几何条目（IR2-F-02 / 03 / 04 / 05 / 06）的判据都是「屏上两块矩形互不相交 / 在屏内」，
   单测只能按渲染层写下的行内像素与盒模型估算复原；这里起 Chromium 用 getBoundingClientRect 实量。 */

/** 面板实际缩放：与 shared/overlay/geometry.overlayEffectiveScale 同口径 */
function effectiveScale(user, innerH) {
  return Math.round(Math.max(0.8, Math.min(2, innerH / 1080)) * user * 1000) / 1000;
}

/** 我方面板停在屏顶右侧的像素落位（旧版位置 / 手动拖回屏顶）：F-03 用它让面板与奥秘浮窗同处一排 */
function pinnedDeckPos(W, H, user) {
  const gap = Math.max(4, Math.round(H * 0.006));
  return { x: Math.round(W - gap - 280 * effectiveScale(user, H)), y: Math.round(H * 0.1) };
}

/** 逐个视口开悬浮层页、量一次，汇总成 { pass, detail } */
async function overlayCases(browser, origin, cases, measure, judge) {
  const detail = [];
  for (const c of cases) {
    const r = await withPage(
      browser,
      origin,
      c.scenario,
      {
        page: 'overlay',
        lang: c.lang ?? 'en-US',
        viewport: { width: c.w, height: c.h },
        settings: c.settings,
        query: c.query,
      },
      async (page) => {
        await settle(page, 500);
        return page.evaluate(measure);
      },
    );
    const reasons = judge(r, c);
    detail.push({
      case: `${c.scenario} ${c.w}x${c.h} ${c.label ?? ''}`.trim(),
      pass: !reasons.length,
      reasons,
      ...r,
    });
  }
  return { pass: detail.length > 0 && detail.every((d) => d.pass), detail };
}

/** 页面里执行：两块矩形的交叠（像素面积）与比例（÷ 较小者面积） */
const RECT_HELPERS = `
  window.__r7Rect = (el) => { const x = el.getBoundingClientRect(); return { l: x.left, t: x.top, r: x.right, b: x.bottom, w: x.width, h: x.height }; };
  window.__r7Hit = (a, b) => { const ix = Math.min(a.r, b.r) - Math.max(a.l, b.l); const iy = Math.min(a.b, b.b) - Math.max(a.t, b.t); return ix > 0 && iy > 0 ? { area: ix * iy, ratio: (ix * iy) / Math.min(a.w * a.h, b.w * b.h), ix } : null; };
`;

checks.push(
  {
    id: 'IR2-F-02',
    title: '对手 9 张手牌（真实金标形态）的标记胶囊互不压盖：任意两枚重叠 ≤10%',
    async run(browser, origin) {
      const cases = [
        [1280, 800],
        [1366, 768],
        [1920, 1080],
        [2560, 1080],
      ].map(([w, h]) => ({ scenario: 'ovl-constructed', w, h }));
      return {
        ...(await overlayCases(
          browser,
          origin,
          cases,
          `(() => { ${RECT_HELPERS}
            const chips = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')].map(window.__r7Rect);
            const pairs = [];
            for (let i = 0; i < chips.length; i += 1)
              for (let j = i + 1; j < chips.length; j += 1) {
                const hit = window.__r7Hit(chips[i], chips[j]);
                if (hit) pairs.push([i, j, Math.round(hit.ratio * 100) / 100]);
              }
            return { n: chips.length, pairs };
          })()`,
          (r) => {
            const out = [];
            if (r.n !== 9) out.push(`胶囊 ${r.n} 枚（应为 9）`);
            for (const [i, j, ratio] of r.pairs)
              if (ratio > 0.1) out.push(`${i}/${j} 重叠 ${ratio}`);
            return out;
          },
        )),
        expect: '9 枚胶囊两两重叠比例（交叠面积 ÷ 较小者）≤ 0.1',
      };
    },
  },
  {
    id: 'IR2-F-03',
    title: '奥秘候选浮窗不压我方面板（缺省落位与面板停在屏顶两种）',
    async run(browser, origin) {
      const views = [
        [1920, 1080, 1.6],
        [1280, 800, 1.6],
        [1366, 768, 1.4],
        [1024, 768, 1],
      ];
      const cases = views.flatMap(([w, h, s]) => [
        { scenario: 'ovl-constructed', w, h, label: `s${s} 缺省`, settings: { overlayScale: s } },
        {
          scenario: 'ovl-constructed',
          w,
          h,
          label: `s${s} 面板在屏顶`,
          pinned: true,
          settings: { overlayScale: s, overlayPosDeck: pinnedDeckPos(w, h, s) },
        },
      ]);
      return {
        ...(await overlayCases(
          browser,
          origin,
          cases,
          `(() => { ${RECT_HELPERS}
            const box = document.getElementById('secret-cands');
            const deck = document.getElementById('deck-panel');
            const b = window.__r7Rect(box);
            const d = window.__r7Rect(deck);
            return { shown: !box.classList.contains('hidden'), deckShown: !deck.classList.contains('hidden'), box: b, deck: d, hit: window.__r7Hit(b, d) };
          })()`,
          (r, c) => {
            const out = [];
            if (!r.shown) out.push('奥秘浮窗没出来');
            if (!r.deckShown) out.push('我方面板没出来');
            if (r.hit) out.push(`浮窗与面板相交 ${Math.round(r.hit.ix)}px`);
            if (c.pinned && r.box.r > r.deck.l - 4 + 0.5)
              out.push(`浮窗右缘 ${r.box.r.toFixed(1)} > 面板左缘 ${r.deck.l.toFixed(1)} − 4`);
            return out;
          },
        )),
        expect: '#secret-cands 与 #deck-panel 不相交；面板在屏顶时浮窗右缘 ≤ 面板左缘 − 4',
      };
    },
  },
  {
    id: 'IR2-F-04',
    title: '留牌评分格不压两侧面板（16:10 / 4:3 / 1080p × 1.4）',
    async run(browser, origin) {
      const cases = [
        { scenario: 'ovl-mulligan', w: 1280, h: 800 },
        { scenario: 'ovl-mulligan', w: 1024, h: 768 },
        {
          scenario: 'ovl-mulligan',
          w: 1920,
          h: 1080,
          label: 's1.4',
          settings: { overlayScale: 1.4 },
        },
      ];
      return {
        ...(await overlayCases(
          browser,
          origin,
          cases,
          `(() => { ${RECT_HELPERS}
            const cells = [...document.querySelectorAll('#mulligan-options .mulligan-card-stats')].map(window.__r7Rect);
            const hits = [];
            for (const id of ['opp-panel', 'deck-panel']) {
              const el = document.getElementById(id);
              if (!el || el.classList.contains('hidden')) continue;
              const p = window.__r7Rect(el);
              cells.forEach((c, i) => { const hit = window.__r7Hit(p, c); if (hit) hits.push([id, i, Math.round(hit.ix)]); });
            }
            return { cells: cells.length, hits };
          })()`,
          (r) => {
            const out = [];
            if (r.cells !== 4) out.push(`评分格 ${r.cells} 个（应为 4）`);
            for (const [id, i, ix] of r.hits) out.push(`${id} 压第 ${i} 格 ${ix}px`);
            return out;
          },
        )),
        expect: '4 个 .mulligan-card-stats 与可见的 #opp-panel / #deck-panel 均不相交',
      };
    },
  },
  {
    id: 'IR2-F-05',
    title: '我方面板缺省落位不压结束回合按钮估算区（1366×768 / 1280×800）',
    async run(browser, origin) {
      const cases = [
        { scenario: 'ovl-constructed', w: 1366, h: 768 },
        { scenario: 'ovl-constructed', w: 1280, h: 800 },
      ];
      return {
        ...(await overlayCases(
          browser,
          origin,
          cases,
          `(() => { ${RECT_HELPERS}
            const z = document.querySelector('#calib-zones .calib-zone[data-zone="endTurn"]');
            if (!z) return { missing: true };
            const px = (v) => parseFloat(v) || 0;
            const zone = { l: px(z.style.left), t: px(z.style.top), w: px(z.style.width), h: px(z.style.height) };
            zone.r = zone.l + zone.w; zone.b = zone.t + zone.h;
            const d = window.__r7Rect(document.getElementById('deck-panel'));
            const hit = window.__r7Hit(d, zone);
            return { zone, deck: d, covered: hit ? Math.round((hit.area / (zone.w * zone.h)) * 100) : 0, bottomInView: d.b <= innerHeight + 0.5 };
          })()`,
          (r) => {
            if (r.missing) return ['校准层没有结束回合避让区'];
            const out = [];
            if (r.covered > 0) out.push(`我方面板盖住结束回合区 ${r.covered}%`);
            if (!r.bottomInView) out.push('让位后面板底边越出客户区');
            return out;
          },
        )),
        expect: '#deck-panel 与结束回合避让区不相交，底边仍在客户区内',
      };
    },
  },
  {
    id: 'IR2-F-06',
    title: '独立卡组窗（300×640）不放大、只在装不下且缩得下时缩小；头部 ≤50px',
    async run(browser, origin) {
      const cases = ['ovl-mulligan', 'ovl-waiting', 'ovl-constructed'].map((scenario) => ({
        scenario,
        w: 300,
        h: 640,
        query: 'panel=deck',
      }));
      return {
        ...(await overlayCases(
          browser,
          origin,
          cases,
          `(() => {
            const panel = document.getElementById('deck-panel');
            const body = document.getElementById('deck-body');
            const head = panel.querySelector('.panel-header');
            const zoom = parseFloat(getComputedStyle(panel).getPropertyValue('--body-zoom')) || 1;
            return { zoom, header: head.getBoundingClientRect().height, scroll: [body.scrollHeight, body.clientHeight] };
          })()`,
          (r) => {
            const out = [];
            if (r.header > 50) out.push(`头部 ${r.header}px`);
            const fits = r.scroll[0] <= r.scroll[1] + 2;
            if (!(r.zoom >= 0.9 && r.zoom <= 1.1) && !fits)
              out.push(`缩放 ${r.zoom} 且仍要滚动 ${r.scroll.join('/')}`);
            if (r.zoom > 1.001) out.push(`内容被放大到 ${r.zoom}`);
            return out;
          },
        )),
        expect:
          'bodyZoom ≤ 1，且 ∈[0.9,1.1] 或内容装得下（scrollHeight ≤ clientHeight + 2）；头部 ≤ 50px',
      };
    },
  },
);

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
