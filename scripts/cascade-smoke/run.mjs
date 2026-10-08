/**
 * IR-E2-08-r1：主窗「真层叠」冒烟套件。
 *
 * 背景（独立审阅 raw/E2.md IR-E2-08）：主窗 11 个测试文件 217 个用例里，跑层叠 / 布局的用例
 * 为 0——happy-dom 从不加载 CSS，源码锁只能核「声明长什么样」。这份套件起真实 Chromium 加载
 * **已构建**的渲染层，替身 Tauri 的 IPC 面（`tauri-mock.js`），核对此前全绿门禁下也能
 * 合入的层叠回归：
 *   H-01 模态框居中 / H-02 结论条不溢出 / E2-03 表头 sticky /
 *   E2-02 条形数值列右对齐 / E2-04 页头无横向溢出 /
 *   IR2-E-01 结论条文案可见（按钮行先折、文案最多两行）/ IR2-E-02 竞技场职业梯队职业名不截断
 * 以及 IR2 第五波（r7-uicss）的 8 项：计数器表头对列（IR2-E-07）、压暗行透明度链（E-04）、依赖行缩进（E-31）、
 * 取色复位按钮尺寸（E-05）、战绩首拉失败横幅在首屏（E-08）、战绩表行高一致（E-24）、卡组库按钮列右对齐（E-43）、
 * 竞技场右栏不溢出 / 选牌卡名不截（E-12 / E-32）。
 * 另有悬浮层（overlay.html / 独立面板窗）的几何互避五条（IR2 r7-overlay）：
 *   IR2-F-02 对手手牌标记不压盖 / F-03 奥秘浮窗不压我方面板 / F-04 留牌评分格不压面板 /
 *   F-05 我方面板缺省落位让开结束回合 / F-06 独立卡组窗不放大、头部不胀
 *
 * 用户硬性要求「实现代理不跑测试/编译」，所以这份套件只由 CI 的可选作业
 * （`.github/workflows/cascade-smoke.yml`）或人工本机执行，不在本仓库任何 `npm test` /
 * `cargo test` 门禁路径上，也不需要实现代理跑它来验证自己的改动。
 *
 * 用法：`node scripts/cascade-smoke/run.mjs [--main ts|wasm]`（需要先
 * `npm run build:ui && npm run build && npm run stage:tauri` 产出 `dist/tauri`，并安装 `playwright-core` + Chromium，
 * 见工作流文件）；跑完 `node scripts/cascade-smoke/summarize.mjs` 把 `out/summary.json` 汇总成 PASS / FAIL 表。
 *
 * 主窗（r13 w3-switch）：缺省开 tauri.conf.json 的主窗（现为 WASM 主窗 `index.html`），`--main ts`（或
 * `HM_SMOKE_MAIN=ts`）开 TS 主窗 `renderer/index.html` 作对照——两者 DOM / 类名 1:1，断言与选择器不分构建；
 * 悬浮层几何五条始终开 TS 的 `renderer/overlay.html`。每条结果带 `main` 字段记本次开的是哪个。
 * WASM 设置页的行由宿主 `get-settings-ui-schema` 下发：设置页四条（`needsSettingsSchema`）在 WASM 主窗上要
 * `HM_SMOKE_SETTINGS_SCHEMA=<宿主 settings_ui_schema() 产出的 JSON>`，没给时记 SKIP（`skip: true`，不算失败）。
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
import { OVERLAY_PAGE } from '../lib/mainWindow.mjs';
import { startServer } from './server.mjs';
import { MAIN_BUILD, MAIN_PAGE, launch, openScenario, settle } from './harness.mjs';
import { scenario as buildScenario } from './scenarios.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const DIST = path.join(REPO_ROOT, 'dist/tauri');
const OUT_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), 'out');

for (const page of [MAIN_PAGE, OVERLAY_PAGE]) {
  if (!fs.existsSync(path.join(DIST, page))) {
    console.error(
      `[cascade-smoke] ${path.join(DIST, page)} 不存在——先跑 ` +
        '"npm run build:ui && npm run build && npm run stage:tauri" 产出前端产物' +
        '（WASM 主窗页只在 tauri.conf.json 主窗 url = index.html 时装配）',
    );
    process.exit(2);
  }
}

/**
 * 设置页宿主元数据（WASM 设置页的行由 `get-settings-ui-schema` 下发）：`HM_SMOKE_SETTINGS_SCHEMA` 指向宿主
 * `settings_ui_schema()` 真实产出的 JSON（回包整形，替身原样回给页面）；没给为 null。
 */
const SETTINGS_SCHEMA = (() => {
  const file = process.env.HM_SMOKE_SETTINGS_SCHEMA;
  if (!file) return null;
  return JSON.parse(fs.readFileSync(path.resolve(file), 'utf8'));
})();

async function withPage(browser, origin, name, opts, run) {
  const sc = buildScenario(name, {
    repoRoot: REPO_ROOT,
    lang: opts.lang || 'zh-CN',
    settings: opts.settings,
  });
  if (SETTINGS_SCHEMA) sc.settingsUiSchema = SETTINGS_SCHEMA;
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

/**
 * IR2-E-01：结论条文案的可见性（回调在页面里执行）。
 * - 全部可见：scrollWidth <= clientWidth 且 scrollHeight <= clientHeight（两行截断时 scrollHeight 更高）；
 * - 可见比例：逐字取 Range 的包围盒，落在 .lead 盒内的非空白字符 / 全部非空白字符
 *   （单行省略时右侧越界、两行截断时第三行越出下沿，都算不可见）；
 * - 错误原因可见：结论条复述的那条 err 行短因（.kv.err 的 .v 文案），其前 16 个字落在盒内；
 * - 计数可见：多条 err 时，侧栏胶囊的「n 项错误 / n errors」在结论条文案里的那一段落在盒内；
 * - 可见行数：(clientHeight − padding-top) / line-height。
 */
function readHeroLead(page) {
  return page.evaluate(() => {
    const hero = document.querySelector('.status-hero');
    const lead = document.getElementById('status-hero-lead');
    const ic = hero && hero.querySelector(':scope > .ic');
    const row = hero && hero.querySelector(':scope > .btn-row');
    if (!hero || !lead || !ic || !row)
      return { missing: { hero: !!hero, lead: !!lead, ic: !!ic, row: !!row } };
    const hr = hero.getBoundingClientRect();
    const lr = lead.getBoundingClientRect();
    const ir = ic.getBoundingClientRect();
    const rr = row.getBoundingClientRect();
    const cs = getComputedStyle(lead);
    const text = lead.textContent || '';
    const node = lead.firstChild && lead.firstChild.nodeType === 3 ? lead.firstChild : null;
    const inBox = (r) =>
      r.left >= lr.left - 1.5 &&
      r.right <= lr.right + 1.5 &&
      r.top >= lr.top - 2 &&
      r.bottom <= lr.bottom + 2;
    const rects = (start, end) => {
      const range = document.createRange();
      range.setStart(node, start);
      range.setEnd(node, end);
      return [...range.getClientRects()].filter((r) => r.width > 0);
    };
    const spanVisible = (start, len) => {
      if (!node || start < 0 || len <= 0) return false;
      const got = rects(start, Math.min(text.length, start + len));
      return got.length > 0 && got.every(inBox);
    };
    let chars = 0;
    let visibleChars = 0;
    if (node) {
      for (let i = 0; i < text.length; i += 1) {
        if (/\s/.test(text[i])) continue;
        chars += 1;
        if (spanVisible(i, 1)) visibleChars += 1;
      }
    }
    const errKvs = [...document.querySelectorAll('#tab-status .st-group .kv.err:not(.hidden)')];
    const reasons = errKvs
      .map((kv) => ((kv.querySelector('.v') || {}).textContent || '').trim())
      .filter(Boolean);
    const reason = reasons.find((r) => text.includes(r)) || null;
    const pill = document.querySelector('#health-pill .txt');
    const countPhrase = errKvs.length > 1 && pill ? (pill.textContent || '').trim() : '';
    const lineHeight = parseFloat(cs.lineHeight) || 20;
    const padTop = parseFloat(cs.paddingTop) || 0;
    return {
      kind: ['ok', 'warn', 'err'].find((k) => hero.classList.contains(k)) || '',
      text,
      clientWidth: lead.clientWidth,
      scrollWidth: lead.scrollWidth,
      clientHeight: lead.clientHeight,
      scrollHeight: lead.scrollHeight,
      visibleRatio: chars ? visibleChars / chars : 0,
      visibleLines: Math.round((lead.clientHeight - padTop) / lineHeight),
      errRows: errKvs.length,
      reason,
      reasonVisible: reason ? spanVisible(text.indexOf(reason), Math.min(16, reason.length)) : null,
      countPhrase,
      countVisible: countPhrase ? spanVisible(text.indexOf(countPhrase), countPhrase.length) : null,
      heroRight: hr.right,
      heroHeight: hr.height,
      leadRight: lr.right,
      leadWidth: lr.width,
      icTop: ir.top,
      leadTop: lr.top,
      buttonsWrapped: rr.top >= lr.bottom - 1,
    };
  });
}

/** IR2-E-01：结论条 × 场景 × 语言 × 视口 */
const HERO_CASES = [
  { scenario: 'status-ok', lang: 'zh-CN', viewport: { width: 820, height: 600 } },
  { scenario: 'status-ok', lang: 'en-US', viewport: { width: 1000, height: 700 } },
  { scenario: 'status-ok', lang: 'zh-CN', viewport: { width: 1000, height: 700 } },
  { scenario: 'status-ok', lang: 'en-US', viewport: { width: 820, height: 600 } },
  { scenario: 'status-err-many', lang: 'zh-CN', viewport: { width: 1000, height: 700 } },
  { scenario: 'status-err-many', lang: 'en-US', viewport: { width: 1000, height: 700 } },
  { scenario: 'status-err-many', lang: 'zh-CN', viewport: { width: 820, height: 600 } },
  { scenario: 'status-err-many', lang: 'en-US', viewport: { width: 820, height: 600 } },
];

/** 一个结论条用例的判定 */
function judgeHero(c, m) {
  if (m.missing) return { pass: false, reasons: ['结论条节点缺失'] };
  const reasons = [];
  const full = m.scrollWidth <= m.clientWidth && m.scrollHeight <= m.clientHeight;
  if (c.scenario === 'status-ok') {
    if (m.kind !== 'ok') reasons.push(`健康态场景的结论条不是 ok（${m.kind}）——替身数据漂移`);
    if (!full) reasons.push('文案没有完整显示（scrollWidth > clientWidth 或被截行）');
  } else {
    if (m.kind !== 'err') reasons.push(`多错误场景的结论条不是 err（${m.kind}）`);
    if (m.errRows < 2) reasons.push(`多错误场景只有 ${m.errRows} 条 err 行——替身数据漂移`);
    if (!full) {
      if (m.visibleRatio < 0.6)
        reasons.push(`文案可见比例 ${(m.visibleRatio * 100).toFixed(0)}% < 60%`);
      if (!m.reasonVisible) reasons.push('复述的错误原因不在可见区域');
      if (!m.countVisible) reasons.push(`错误计数「${m.countPhrase}」不在可见区域`);
    }
  }
  if (m.visibleLines > 2) reasons.push(`文案可见 ${m.visibleLines} 行（上限 2 行）`);
  if (m.leadRight > m.heroRight + 1) reasons.push('文案越出卡片右缘');
  if (Math.abs(m.icTop - m.leadTop) > 4) reasons.push('图标与文案不在同一行（IR-H-02）');
  return { pass: reasons.length === 0, reasons };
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
    id: 'IR2-E-01',
    title:
      '结论条文案可见（最小 820×600 / 出厂 1000×700 × 中英 × 健康态 / 多错误态；放不下时按钮行先折，文案最多两行）',
    async run(browser, origin) {
      const detail = [];
      for (const c of HERO_CASES) {
        const m = await withPage(
          browser,
          origin,
          c.scenario,
          { viewport: c.viewport, lang: c.lang },
          (page) => readHeroLead(page),
        );
        detail.push({
          scenario: c.scenario,
          lang: c.lang,
          viewport: `${c.viewport.width}x${c.viewport.height}`,
          ...judgeHero(c, m),
          ...m,
        });
      }
      return {
        pass: detail.length === HERO_CASES.length && detail.every((d) => d.pass),
        detail,
        expect:
          '健康态：.lead scrollWidth<=clientWidth 且 scrollHeight<=clientHeight（文案完整）；' +
          '多错误态：文案完整，或可见字符 >=60% 且复述的错误原因（前 16 字）与「n 项错误」计数都在可见区域；' +
          '所有用例：可见行数 <=2、文案不越出卡片、图标与文案同一行（|icTop-leadTop|<=4）',
      };
    },
  },
  {
    id: 'IR2-E-02',
    title: '竞技场职业梯队职业名不截断（出厂 1000×700 / 最小 820×600 × 中英，普通 + 地下各 11 行）',
    async run(browser, origin) {
      const detail = [];
      for (const lang of ['zh-CN', 'en-US']) {
        for (const viewport of [
          { width: 1000, height: 700 },
          { width: 820, height: 600 },
        ]) {
          const r = await withPage(
            browser,
            origin,
            'arena-ladder',
            { viewport, lang },
            async (page) => {
              await gotoTab(page, 'arena');
              await page.waitForFunction(
                (n) =>
                  document.querySelectorAll('#arena-class-ladder-host .arena-ladder-name').length >=
                  n,
                11,
                { timeout: 10_000 },
              );
              await settle(page, 200);
              return page.evaluate(() => {
                const side = document.getElementById('arena-side');
                const host = document.getElementById('arena-class-ladder-host');
                const rows = [...host.querySelectorAll('.arena-ladder-row')].map((row) => {
                  const name = row.querySelector('.arena-ladder-name');
                  const track = row.querySelector('.arena-ladder-track');
                  return {
                    text: name.textContent,
                    clientWidth: name.clientWidth,
                    scrollWidth: name.scrollWidth,
                    track: track ? Math.round(track.getBoundingClientRect().width) : null,
                  };
                });
                return {
                  rows,
                  // IR2-E-12（另案，只记录不判定）：梯队卡是否越出右栏
                  sideRight: side ? side.getBoundingClientRect().right : null,
                  hostRight: host.getBoundingClientRect().right,
                };
              });
            },
          );
          const truncated = r.rows.filter((x) => x.scrollWidth > x.clientWidth);
          const tracks = r.rows.map((x) => x.track).filter((x) => x !== null);
          detail.push({
            lang,
            viewport: `${viewport.width}x${viewport.height}`,
            pass: r.rows.length >= 11 && truncated.length === 0,
            rows: r.rows.length,
            truncated,
            trackMin: tracks.length ? Math.min(...tracks) : null,
            trackMax: tracks.length ? Math.max(...tracks) : null,
            sideRight: r.sideRight,
            hostRight: r.hostRight,
          });
        }
      }
      return {
        pass: detail.length === 4 && detail.every((d) => d.pass),
        detail,
        expect:
          '每个 .arena-ladder-name scrollWidth<=clientWidth（职业名不出省略号；挤不下时由细条让宽到下限），' +
          '且每个用例至少量到 11 行',
      };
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
  /* ───────── IR2（r7-uicss，第五波）：主窗布局 / 对比度的真层叠复核 ───────── */
  {
    id: 'IR2-E-07',
    needsSettingsSchema: true,
    title: '计数器表头「我 / 对手」各落在对应下拉列正上方（专家模式设置页，1000×700 zh / en）',
    async run(browser, origin) {
      const detail = [];
      for (const lang of ['zh-CN', 'en-US']) {
        const r = await withPage(
          browser,
          origin,
          'settings-expert',
          { viewport: { width: 1000, height: 700 }, lang },
          async (page) => {
            await gotoTab(page, 'settings');
            await page.evaluate(() => {
              const fold = document.querySelector('details.fold[data-tone="turn"]');
              if (fold) fold.open = true;
              document.getElementById('counter-modes')?.scrollIntoView({ block: 'start' });
            });
            await settle(page, 300);
            return page.evaluate(() => {
              const head = document.getElementById('counter-modes');
              const spans = head ? [...head.children].filter((c) => c.tagName === 'SPAN') : [];
              const textCenter = (el) => {
                const range = document.createRange();
                range.selectNodeContents(el);
                const b = range.getBoundingClientRect();
                return b.left + b.width / 2;
              };
              // .cm-row 是 `display: contents`（行里三格直接落进小节的三列栅格），自身没有盒子，
              // getBoundingClientRect() 恒为 0——按行里第一个下拉判可见（此前按行本身判，永远找不到行）
              const row = [...document.querySelectorAll('.counter-tone-rows .cm-row')].find(
                (r) => (r.querySelector('select')?.getBoundingClientRect().height ?? 0) > 0,
              );
              const sels = row ? [...row.querySelectorAll('select')] : [];
              if (spans.length < 3 || sels.length < 2) return { missing: true };
              const box = (el) => {
                const b = el.getBoundingClientRect();
                return [b.left, b.right];
              };
              return {
                mine: textCenter(spans[1]),
                opp: textCenter(spans[2]),
                mineSel: box(sels[0]),
                oppSel: box(sels[1]),
              };
            });
          },
        );
        const inside = (x, [a, b]) => x >= a && x <= b;
        const pass = !r.missing && inside(r.mine, r.mineSel) && inside(r.opp, r.oppSel);
        detail.push({ lang, pass, ...r });
      }
      return {
        pass: detail.every((d) => d.pass),
        detail,
        expect: '表头「我」文字中心落在首行第一个下拉 [left,right] 内，「对手」落在第二个下拉内',
      };
    },
  },
  {
    id: 'IR2-E-04',
    needsSettingsSchema: true,
    title:
      '设置页依赖未开启的行：说明段 / 行名的透明度链为 1（不再整行 .45），行名与说明同为三级字色',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'settings-expert',
        { viewport: { width: 1280, height: 800 }, lang: 'zh-CN' },
        async (page) => {
          await gotoTab(page, 'settings');
          await settle(page, 300);
          const r = await page.evaluate(() => {
            const chain = (el) => {
              let o = 1;
              for (let cur = el; cur && cur !== document.documentElement; cur = cur.parentElement)
                o *= Number(getComputedStyle(cur).opacity);
              return Math.round(o * 1000) / 1000;
            };
            const rows = [...document.querySelectorAll('.dep.off')].filter(
              (r) => r.getBoundingClientRect().height > 0,
            );
            const normalHint = document.querySelector('.setting-row:not(.dep) .hnt');
            const text3 = normalHint ? getComputedStyle(normalHint).color : null;
            return {
              rows: rows.length,
              text3,
              items: rows.slice(0, 12).map((row) => {
                const lbl = row.querySelector('.lbl, .k');
                const hnt = row.querySelector('.hnt');
                return {
                  row: row.className,
                  lblOpacity: lbl ? chain(lbl) : null,
                  hntOpacity: hnt ? chain(hnt) : null,
                  lblColor: lbl ? getComputedStyle(lbl).color : null,
                };
              }),
            };
          });
          const pass =
            r.rows > 0 &&
            r.items.every(
              (it) =>
                (it.lblOpacity === null || it.lblOpacity === 1) &&
                (it.hntOpacity === null || it.hntOpacity === 1) &&
                (it.lblColor === null || it.lblColor === r.text3),
            );
          return {
            pass,
            detail: r,
            expect:
              '.dep.off 行里 .lbl / .hnt 的祖先 opacity 连乘 = 1；行名颜色 = 普通行说明段颜色（--hm-text-3）',
          };
        },
      );
    },
  },
  {
    id: 'IR2-E-31',
    needsSettingsSchema: true,
    // 审阅时「悬浮层不透明度 / 缩放 / 字号」在外观组、缩进挂在「强调色」下；IR2-G-23 起两种模式都归悬浮层组、
    // 紧跟「启用游戏内悬浮层」（raw 验收的另一条路「挪到悬浮层组」），判据改为与同组依赖行同一起点
    title:
      '依赖行缩进：悬浮层不透明度归悬浮层组、与同组依赖行（独立面板窗）行名同一起点，外观组无依赖悬浮层开关的行；浏览器源地址键值行与同组依赖行同一起点',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'settings-expert',
        { viewport: { width: 1280, height: 800 }, lang: 'en-US' },
        async (page) => {
          await gotoTab(page, 'settings');
          await settle(page, 300);
          const r = await page.evaluate(() => {
            const rowOf = (id) => document.getElementById(id)?.closest('.setting-row') ?? null;
            const lblLeft = (id) =>
              rowOf(id)?.querySelector('.lbl')?.getBoundingClientRect().left ?? null;
            const kv = document.querySelector('.kv.dep.dep-http .k');
            return {
              opacityGroup:
                rowOf('set-opacity')?.closest('.settings-fold')?.getAttribute('data-group') ?? null,
              appearanceDepOverlay: document.querySelectorAll(
                '.settings-fold[data-group="appearance"] .setting-row.dep-overlay',
              ).length,
              opacity: lblLeft('set-opacity'),
              sibling: lblLeft('set-extra-windows'),
              kv: kv ? kv.getBoundingClientRect().left : null,
              port: lblLeft('set-http-overlay-port'),
            };
          });
          const near = (a, b) => a !== null && b !== null && Math.abs(a - b) <= 1;
          return {
            pass:
              r.opacityGroup === 'overlay' &&
              r.appearanceDepOverlay === 0 &&
              near(r.opacity, r.sibling) &&
              near(r.kv, r.port),
            detail: r,
            expect:
              '不透明度行在悬浮层组；外观组 .dep-overlay 行数 = 0；|不透明度.lbl.left − 独立面板窗.lbl.left| ≤ 1；|浏览器源地址.k.left − 端口.lbl.left| ≤ 1',
          };
        },
      );
    },
  },
  {
    id: 'IR2-E-05',
    needsSettingsSchema: true,
    title: '取色行「恢复默认」是 ≥24×24 的图标按钮且带 tooltip（强调色 / 背景色两枚）',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'settings-expert',
        { viewport: { width: 1000, height: 700 }, lang: 'zh-CN' },
        async (page) => {
          await gotoTab(page, 'settings');
          await settle(page, 300);
          const r = await page.evaluate(() =>
            ['btn-skin-accent-reset', 'btn-skin-bg-color-reset'].map((id) => {
              const el = document.getElementById(id);
              const b = el ? el.getBoundingClientRect() : null;
              return {
                id,
                w: b ? b.width : 0,
                h: b ? b.height : 0,
                tip: el ? el.getAttribute('data-tip') : null,
                icon: !!el?.querySelector('svg use'),
              };
            }),
          );
          return {
            pass: r.every((x) => x.w >= 24 && x.h >= 24 && !!x.tip && x.icon),
            detail: r,
            expect: '两枚复位控件 ≥24×24、有复位图标、data-tip 非空（修前 8×8 无字圆点）',
          };
        },
      );
    },
  },
  {
    id: 'IR2-E-08',
    title: '战绩首页拉取失败：页顶错误横幅与「重试」在出厂 1000×700 首屏内，四格「—」指标收起',
    async run(browser, origin) {
      const detail = [];
      for (const lang of ['zh-CN', 'en-US']) {
        const r = await withPage(
          browser,
          origin,
          'matches-fail',
          { viewport: { width: 1000, height: 700 }, lang },
          async (page) => {
            await gotoTab(page, 'matches');
            await settle(page, 600);
            return page.evaluate(() => {
              const banner = document.getElementById('matches-load-error');
              const retry = document.getElementById('btn-matches-load-retry');
              const metrics = document.getElementById('matches-metrics');
              const vis = (el) => !!el && getComputedStyle(el).display !== 'none';
              return {
                bannerVisible: vis(banner),
                bannerBottom: banner ? banner.getBoundingClientRect().bottom : null,
                retryBottom: retry ? retry.getBoundingClientRect().bottom : null,
                metricsVisible: vis(metrics),
                innerHeight: window.innerHeight,
              };
            });
          },
        );
        const pass =
          r.bannerVisible &&
          r.bannerBottom !== null &&
          r.bannerBottom <= r.innerHeight &&
          r.retryBottom !== null &&
          r.retryBottom <= r.innerHeight &&
          !r.metricsVisible;
        detail.push({ lang, pass, ...r });
      }
      return {
        pass: detail.every((d) => d.pass),
        detail,
        expect:
          '横幅可见且 bottom<=innerHeight、「重试」bottom<=innerHeight、#matches-metrics 不显示',
      };
    },
  },
  {
    id: 'IR2-E-24',
    title:
      '战绩表（地下竞技场 / 战棋 / 天梯混排，1000×700 英文）行高一致、无横向溢出；筛选条两颗按钮同一行',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'matches-mixed',
        { viewport: { width: 1000, height: 700 }, lang: 'en-US' },
        async (page) => {
          await gotoTab(page, 'matches');
          await page.waitForFunction(
            () => !!document.querySelector('#matches-body tr.match-row'),
            null,
            {
              timeout: 10_000,
            },
          );
          await settle(page, 300);
          const r = await page.evaluate(() => {
            const rows = [...document.querySelectorAll('#matches-body tr.match-row')].slice(0, 24);
            const hs = rows.map((tr) => Math.round(tr.getBoundingClientRect().height));
            const content = document.getElementById('content');
            const more = document.getElementById('btn-filter-more').getBoundingClientRect();
            const clear = document.getElementById('btn-filter-clear').getBoundingClientRect();
            // NEW-ui-css-02（r8-ui）：有笔记的行，时间格里的笔记标记整枚落在单元格内容区里（没被省略号吞掉）
            const noteRows = rows.filter((tr) => tr.classList.contains('has-note'));
            const noteMarks = noteRows.map((tr) => {
              const td = tr.querySelector('td');
              const mark = td.querySelector('.match-note-mark');
              const cellRect = td.getBoundingClientRect();
              const mr = mark ? mark.getBoundingClientRect() : { width: 0, right: 0 };
              const pad = parseFloat(getComputedStyle(td).paddingRight) || 0;
              return {
                w: Math.round(mr.width),
                slack: Math.round(cellRect.right - pad - mr.right),
                timeCut: (() => {
                  const t = td.querySelector('.match-time');
                  return t ? t.scrollWidth > t.clientWidth : true;
                })(),
              };
            });
            return {
              rows: rows.length,
              minH: Math.min(...hs),
              maxH: Math.max(...hs),
              contentScroll: content.scrollWidth,
              contentClient: content.clientWidth,
              moreTop: more.top,
              clearTop: clear.top,
              noteRows: noteRows.length,
              noteMarks,
            };
          });
          const pass =
            r.rows > 0 &&
            r.maxH - r.minH <= 1 &&
            r.contentScroll <= r.contentClient + 1 &&
            Math.abs(r.moreTop - r.clearTop) <= 2 &&
            r.noteRows > 0 &&
            r.noteMarks.every((m) => m.w >= 12 && m.slack >= -1);
          return {
            pass,
            detail: r,
            expect:
              '行高 max−min ≤1（修前战棋 / 地下竞技场行 48、其余 36）；#content 无横向溢出；两颗按钮 top 相差 ≤2；' +
              '有笔记的行笔记标记宽 ≥12 且右缘不越过单元格内容区（NEW-ui-css-02；timeCut 只记录时间文字是否被截）',
          };
        },
      );
    },
  },
  {
    id: 'IR2-E-43',
    title:
      '卡组库（最小尺寸 820×600 中文）每行「使用 / ⋯」贴行右缘，长名卡组不再把按钮挤到第二行最左',
    async run(browser, origin) {
      return withPage(
        browser,
        origin,
        'decklib-long',
        { viewport: { width: 820, height: 600 }, lang: 'zh-CN' },
        async (page) => {
          await gotoTab(page, 'decklib');
          await page.waitForFunction(
            () => document.querySelectorAll('.decklib-head').length >= 5,
            null,
            {
              timeout: 10_000,
            },
          );
          await settle(page, 300);
          const r = await page.evaluate(() =>
            [...document.querySelectorAll('.decklib-head')].map((head) => {
              const h = head.getBoundingClientRect();
              const a = head.querySelector('.decklib-actions').getBoundingClientRect();
              const n = head.querySelector('.decklib-name').getBoundingClientRect();
              return {
                gap: Math.round(h.right - a.right),
                sameLine: Math.abs(a.top - n.top) < n.height,
              };
            }),
          );
          return {
            pass: r.length >= 5 && r.every((x) => x.gap <= 12 && x.sameLine),
            detail: r,
            expect: '每行 .decklib-actions 右缘与行右缘差 ≤12px，且与卡名同一行',
          };
        },
      );
    },
  },
  {
    id: 'IR2-E-12/32',
    title: '竞技场：1000×700 英文右栏不溢出栅格 / 视口；1280×800 英文选牌卡名截断 ≤5%',
    async run(browser, origin) {
      const detail = [];
      for (const vp of [
        { width: 1000, height: 700 },
        { width: 1280, height: 800 },
      ]) {
        const r = await withPage(
          browser,
          origin,
          'arena-runs',
          { viewport: vp, lang: 'en-US' },
          async (page) => {
            await gotoTab(page, 'arena');
            // IR2-E-40（r7-ui-b）起已结束的轮次默认折叠成一行摘要，选牌卡名行要点开「选牌 N 张」才渲染；
            // 替身里唯一的一轮是已结束的，旧判据「页面上直接有 ≥20 个选牌卡名」在折叠后不再成立
            //（int/r7 79f6409e 实测超时）。本条量的是选牌卡名的排版，照用户的操作先展开这一轮，判据不变
            await page.locator('[data-run-id="run-smoke-1"] .arena-picks-toggle').click();
            await page.waitForFunction(
              () => document.querySelectorAll('.arena-picks .name').length >= 20,
              null,
              {
                timeout: 10_000,
              },
            );
            await settle(page, 300);
            return page.evaluate(() => {
              const tab = document.getElementById('tab-arena').getBoundingClientRect();
              const side = document.getElementById('arena-side').getBoundingClientRect();
              const names = [...document.querySelectorAll('.arena-picks .name')];
              const cut = names.filter((n) => n.scrollWidth > n.clientWidth + 1).length;
              return {
                tabRight: tab.right,
                sideRight: side.right,
                pageScroll: document.documentElement.scrollWidth,
                innerWidth: window.innerWidth,
                names: names.length,
                cut,
              };
            });
          },
        );
        const pass =
          r.sideRight <= r.tabRight - 27 &&
          r.pageScroll <= r.innerWidth &&
          (vp.width < 1280 || r.cut <= Math.floor(r.names * 0.05));
        detail.push({ viewport: `${vp.width}x${vp.height}`, pass, ...r });
      }
      return {
        pass: detail.every((d) => d.pass),
        detail,
        expect:
          '右栏右缘 ≤ 页栅格内缘（tab.right − 28 + 1）且页面无横向滚动；1280 宽截断的卡名 ≤5%',
      };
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
  const { server, origin } = await startServer({ root: DIST, index: MAIN_PAGE });
  const browser = await launch();
  const results = [];
  console.log(`[cascade-smoke] 主窗：${MAIN_BUILD}（${MAIN_PAGE}），悬浮层：${OVERLAY_PAGE}`);
  try {
    for (const check of checks) {
      if (check.needsSettingsSchema && MAIN_BUILD === 'wasm' && !SETTINGS_SCHEMA) {
        results.push({
          id: check.id,
          title: check.title,
          main: MAIN_BUILD,
          pass: false,
          skip: true,
          detail: {
            reason:
              'WASM 设置页的行由宿主 get-settings-ui-schema 下发，替身没有这份回包：' +
              '设 HM_SMOKE_SETTINGS_SCHEMA=<settings_ui_schema() 产出的 JSON> 再跑',
          },
          expect: '（未跑）',
        });
        continue;
      }
      let outcome;
      try {
        outcome = await check.run(browser, origin);
      } catch (err) {
        outcome = { pass: false, detail: { error: String(err && err.stack ? err.stack : err) } };
      }
      results.push({ id: check.id, title: check.title, main: MAIN_BUILD, ...outcome });
    }
  } finally {
    await browser.close();
    server.close();
  }

  fs.writeFileSync(path.join(OUT_DIR, 'summary.json'), JSON.stringify(results, null, 2));
  let bad = 0;
  let skipped = 0;
  for (const r of results) {
    const mark = r.pass ? 'PASS' : r.skip ? 'SKIP' : 'FAIL';
    if (r.skip) skipped += 1;
    else if (!r.pass) bad += 1;
    console.log(`[${mark}] ${r.id} ${r.title}`);
    console.log(`       期望: ${r.expect ?? ''}`);
    console.log(`       实测: ${JSON.stringify(r.detail)}`);
  }
  const ran = results.length - skipped;
  console.log(
    `\ncascade-smoke（主窗 ${MAIN_BUILD}）: ${ran - bad}/${ran} passed` +
      (skipped ? `，${skipped} 条 SKIP` : ''),
  );
  if (bad > 0) process.exitCode = 1;
}

await main();
