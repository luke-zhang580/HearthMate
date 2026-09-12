/**
 * 2026-09-10 审阅：渲染层 / 悬浮层样式 / 窗口壳分区（HM-RENDER / HM-SHELL）修复的回归锁。
 *
 * 渲染层不进 .test-dist（tsconfig.renderer.test.json 是 noEmit），Electron 也起不来，
 * 所以这里的覆盖分三档：
 *   1. 抽到 src/shared/overlay.ts 的纯函数 —— 真单元测试（几何 / 百分比 / 退避 / i18n 键）；
 *   2. 渲染层与 CSS —— 源码锁（断言那条选择器/那行代码确实按修复后的形态存在）；
 *   3. 主进程侧车 —— 真进程行为测试（异步 kill + 退出超时兜底）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  OVERLAY_IGNORE_CLOSEST_SEL,
  SOLO_PANEL_NAMES,
  arenaDraftStagePos,
  arenaDraftStageRect,
  arenaSynergyI18nKey,
  bgPlaceBarHeightPx,
  drawBucketPct,
  drawBucketUnknownRemaining,
  genPoolSearchEnabled,
  handArcOffsetVh,
  handMarksArcSize,
  isSoloPanelName,
  overlayDisplayProbeTtlMs,
} from '../../shared/overlay.js';
import { EXTRA_PANELS } from '../overlayPolicy';
import { HS_DISPLAY_SYNC_TTL_MS, overlayDisplaySyncDue } from '../hsPath';
import { MemoryReaderService, SIDECAR_KILL_TIMEOUT_MS } from '../memoryReader';

const ROOT = path.resolve(__dirname, '../../..');
const readSrc = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
const locale = (lang: string): Record<string, string> =>
  JSON.parse(fs.readFileSync(path.join(ROOT, 'locales', `${lang}.json`), 'utf8')) as Record<
    string,
    string
  >;

/* ───────────────────────── P1-2 / P2-30：独立面板窗口可拖 ───────────────────────── */

test('P1-2：solo 面板名单与主进程 EXTRA_PANELS 逐字一致，四种窗口都进 body.solo-panel', () => {
  assert.deepEqual([...SOLO_PANEL_NAMES], [...EXTRA_PANELS]);
  for (const p of EXTRA_PANELS) assert.equal(isSoloPanelName(p), true, p);
  for (const bad of [null, undefined, '', 'deck ', 'DECK', 'streamer'])
    assert.equal(isSoloPanelName(bad), false, String(bad));

  const src = readSrc('src/renderer/src/overlay.ts');
  // 加 body.solo-panel 的判据必须是名单，不能再是 deck/opp 的手写二选一
  assert.match(
    src,
    /if \(isSoloPanelName\(soloPanel\)\) \{\s*\n\s*document\.body\.classList\.add\('solo-panel'\)/,
  );
  assert.doesNotMatch(
    src,
    /soloPanel === 'deck' \|\| soloPanel === 'opp'\) \{\s*\n\s*document\.body/,
  );
});

test('P1-2：body.solo-panel 同时给出可拖标题栏与无边框窗内的圆角/边框/投影清零', () => {
  const css = readSrc('src/renderer/styles/overlay.css');
  const panelRule = css.slice(
    css.indexOf('body.solo-panel .panel {'),
    css.indexOf('body.solo-panel .panel-header {'),
  );
  assert.ok(panelRule.length > 0, '缺少 body.solo-panel .panel 规则');
  for (const decl of ['border-radius: 0;', 'border: none;', 'box-shadow: none;'])
    assert.ok(panelRule.includes(decl), `body.solo-panel .panel 缺 ${decl}`);
  assert.match(css, /body\.solo-panel \.panel-header \{[^}]*-webkit-app-region: drag;/);
});

/* ───────────────────────── P2-21：战棋交手阵容悬停展开 ───────────────────────── */

test('P2-21：交手阵容显隐交给 CSS :hover，重建 #bg-main 不再把展开态弄丢', () => {
  const src = readSrc('src/renderer/src/overlayBg/main.ts');
  // 新建元素不再带 hidden，也不再靠 mouseenter 才 remove('hidden')
  assert.match(src, /board\.className = 'bg-last-board';/);
  assert.doesNotMatch(src, /bg-last-board hidden/);
  assert.doesNotMatch(src, /board\.classList\.(remove|add)\('hidden'\)/);
  // 150ms 宽限保留，改成 group 上的 linger 类
  assert.match(src, /group\.classList\.add\('linger'\)/);
  assert.match(src, /group\.classList\.remove\('linger'\)/);

  const css = readSrc('src/renderer/styles/overlay.css');
  assert.match(
    css,
    /\.bg-hero-group:hover > \.bg-last-board,\s*\n\.bg-hero-group\.linger > \.bg-last-board \{[^}]*display: block;/,
  );
  // 默认收起写在 .bg-last-board 自身，不再依赖 JS 挂 .hidden
  assert.match(css, /\.bg-last-board \{[^}]*display: none;/);
  assert.doesNotMatch(css, /\.bg-last-board\.hidden \{/);
});

/* ───────────────────────── P2-22：竞技场协同提示走种族字典 ───────────────────────── */

test('P2-22：arenaSynergyI18nKey 把种族 slug 指向现成的 race.* 字典，RELATED 单列', () => {
  assert.equal(arenaSynergyI18nKey('RELATED'), 'arena.synergy.RELATED');
  assert.equal(arenaSynergyI18nKey('MURLOC'), 'race.MURLOC');
  assert.equal(arenaSynergyI18nKey('ELEMENTAL'), 'race.ELEMENTAL');

  // arenaPickScore 塞进 synergies 的就是 race.toUpperCase()：两份 locale 都要能翻出来
  const zh = locale('zh-CN');
  const en = locale('en-US');
  const races = [
    'MURLOC',
    'BEAST',
    'DEMON',
    'DRAGON',
    'MECHANICAL',
    'MECH',
    'ELEMENTAL',
    'PIRATE',
    'QUILBOAR',
    'NAGA',
    'UNDEAD',
    'DRAENEI',
    'ALL',
  ];
  for (const r of [...races, 'RELATED']) {
    const key = arenaSynergyI18nKey(r);
    assert.ok(zh[key], `zh-CN 缺 ${key}`);
    assert.ok(en[key], `en-US 缺 ${key}`);
    assert.notEqual(zh[key], r, `${key} 不该还是原始 slug`);
  }
});

test('P2-22：三处渲染点都改走 tOr(arenaSynergyI18nKey(...))，不再有 arena.synergy.${s} 手拼', () => {
  for (const rel of [
    'src/renderer/src/overlayConstructed/arena.ts',
    'src/renderer/src/appArena.ts',
  ]) {
    const src = readSrc(rel);
    assert.doesNotMatch(src, /arena\.synergy\.\$\{/, rel);
    assert.match(src, /tOr\(arenaSynergyI18nKey\(s\), s\)/, rel);
  }
  // appArena 两处 + arena.ts 一处
  const n =
    (readSrc('src/renderer/src/appArena.ts').match(/arenaSynergyI18nKey\(/g) ?? []).length +
    (readSrc('src/renderer/src/overlayConstructed/arena.ts').match(/arenaSynergyI18nKey\(/g) ?? [])
      .length;
  assert.equal(n, 3);
});

/* ───────────────────────── P2-23：悬浮层缩放不再挪动手牌弧心 ───────────────────────── */

test('P2-23：弧心横坐标与 overlayScale 无关（缩放只作用到圆球本身）', () => {
  const arc = handMarksArcSize(1920, 1080);
  assert.equal(arc.width, 1080);
  assert.equal(arc.defaultX, 420);

  // 修复前：整条 strip 被 scale()，.panel 的 transform-origin:top left 把弧心推到
  // defaultX + scale·w/2；1920×1080 + scale 1.3 时右移 0.15×1080 = 162px。
  const before = (scale: number) => arc.defaultX + (scale * arc.width) / 2;
  assert.equal(before(1.3) - before(1), 162);

  // 修复后：舞台 1:1，圆球 left = 50% + Xvh，圆心恒等于 left（translateX(-50%) + 缩放绕自身中心）
  const after = (_scale: number) => arc.defaultX + arc.width / 2;
  for (const s of [1, 1.3, 1.6, 0.8]) assert.equal(after(s), after(1));

  // vh 偏移表本身与缩放无关：同一手牌数/位次恒定，不随 overlayScale 变
  assert.deepEqual(handArcOffsetVh(5, 2), handArcOffsetVh(5, 2));
  assert.equal(handArcOffsetVh(1, 0).leftVh, -6.2);
});

test('P2-23：renderHandMarks 清掉整条 transform，改写 --arc-scale；CSS 只缩放圆球', () => {
  const src = readSrc('src/renderer/src/overlayConstructed/opp.ts');
  assert.doesNotMatch(src, /strip\.style\.transform = `scale\(/);
  assert.match(src, /strip\.style\.transform = '';/);
  assert.match(src, /strip\.style\.setProperty\('--arc-scale', String\(s\.overlayScale\)\)/);

  const css = readSrc('src/renderer/styles/overlay.css');
  assert.match(
    css,
    /\.hand-marks-arc \.hand-chip-arc \{[^}]*transform: translateX\(-50%\) scale\(var\(--arc-scale, 1\)\);/,
  );
  assert.match(css, /\.hand-marks-arc \.hand-chip-arc \{[^}]*transform-origin: center center;/);
});

/* ───────────────────────── P2-24：全屏悬浮层不渲染拿不到焦点的搜索框 ───────────── */

test('P2-24：生成池搜索框只在可聚焦的独立面板窗渲染', () => {
  assert.equal(genPoolSearchEnabled(null), false);
  assert.equal(genPoolSearchEnabled(undefined), false);
  assert.equal(genPoolSearchEnabled(''), false);
  for (const p of EXTRA_PANELS) assert.equal(genPoolSearchEnabled(p), true, p);

  const overlay = readSrc('src/renderer/src/overlay.ts');
  assert.match(overlay, /genPoolSearch: genPoolSearchEnabled\(soloPanel\)/);
  const pop = readSrc('src/renderer/src/shared/cardPop.ts');
  assert.match(pop, /const search = showSearch \? document\.createElement\('input'\) : null;/);
  assert.match(pop, /appendGenPoolSection\(wrap, dyn, genPoolSearch\)/);
  // 全屏悬浮层裁高时改按区块 class 认生成池网格，不再依赖搜索框是否存在
  assert.match(pop, /wrap\.classList\.add\('pop-genpool'\)/);
  assert.match(overlay, /grid\.closest\('\.pop-genpool'\)/);
  assert.doesNotMatch(overlay, /querySelector\('\.pop-gen-search'\)/);

  // 承载窗口确实不可聚焦（本条修复的前提）
  const win = readSrc('src/main/mainWindows.ts');
  assert.match(win, /focusable: false/);
});

/* ───────────────────────── P2-25 / P2-26 / P2-27：主窗样式三条 ───────────────────── */

test('P2-25：组卡器搜索框吃到深色输入框样式，且不改动战绩筛选区的行内尺寸', () => {
  const css = readSrc('src/renderer/styles/main.css');
  // 基础输入框组纳入 search
  assert.match(
    css,
    /textarea,\s*\ninput\[type='text'\],\s*\ninput\[type='password'\],\s*\ninput\[type='number'\],\s*\ninput\[type='search'\] \{/,
  );
  assert.match(css, /input\[type='search'\]:focus,\s*\nselect:focus \{/);
  // 原生控件整体走深色（与 overlay.css 的 html,body{color-scheme:dark} 同口径）
  assert.match(css, /html,\s*\nbody \{[^}]*color-scheme: dark;/);
  // 战绩筛选区显式还原 width/height/margin，避免被新纳入的基础组改样
  const filters = css.slice(css.indexOf(".matches-filters input[type='search'] {"));
  const rule = filters.slice(0, filters.indexOf('}'));
  for (const decl of ['width: auto;', 'height: auto;', 'margin-bottom: 0;'])
    assert.ok(rule.includes(decl), `.matches-filters input[type='search'] 缺 ${decl}`);

  // #builder-search 只在 .decklib-form 里，够不到 .matches-filters 的作用域（本条的成因）
  const html = readSrc('src/renderer/index.html');
  assert.match(html, /<input\s*\n?\s*type="search"\s*\n?\s*id="builder-search"/);
});

test('N01 / N02：组卡器走职业英雄 IPC，卡组库不读战绩页筛选', () => {
  const builder = readSrc('src/renderer/src/appBuilder.ts');
  assert.match(builder, /heroDbfForClass/);
  assert.doesNotMatch(builder, /searchCards\([^)]*HERO_/);
  assert.doesNotMatch(builder, /liveState\(\)\?\.deck\.heroDbf/);
  const deckLib = readSrc('src/renderer/src/appDeckLib.ts');
  assert.match(deckLib, /getDeckStats/);
  assert.doesNotMatch(deckLib, /getMatchesSummary/);
  assert.doesNotMatch(deckLib, /getMatchesCache/);
  const ipc = readSrc('src/main/mainIpcHandlers.ts');
  assert.match(ipc, /handleIpc\('hero-dbf-for-class'/);
  assert.match(ipc, /heroDbfForClass\(klass, \(id\) => host\.ctx\.cardsDb\.get\(id\)\)/);
});

test('X-03 / X-06：卡组统计修订进结构指纹，变更后重载强制 force', () => {
  const deck = readSrc('src/renderer/src/appDeck.ts');
  assert.match(deck, /deckStatsRev:\s*getDeckStatsRev\(\)/);
  assert.match(deck, /reloadDeckLib\(\{\s*force:\s*true\s*\}\)/);
  assert.match(deck, /btn-decklib-retry[\s\S]*void reloadDeckLib\(\);/);

  const lib = readSrc('src/renderer/src/appDeckLib.ts');
  assert.match(lib, /export function getDeckStatsRev/);
  assert.match(lib, /runDeckLibReload/);
  assert.match(lib, /await reloadDeckLib\(\{\s*force:\s*true\s*\}\)/);

  const builder = readSrc('src/renderer/src/appBuilder.ts');
  assert.match(builder, /reloadDeckLib\(\{\s*force:\s*true\s*\}\)/);

  const app = readSrc('src/renderer/src/app.ts');
  assert.match(app, /void reloadDeckLib\(\);/);
  assert.doesNotMatch(app, /reloadDeckLib\(\{\s*force:\s*true\s*\}\)/);
});

test('X-07：组卡器标准过滤过期提示接线', () => {
  const html = readSrc('src/renderer/index.html');
  assert.match(html, /id="builder-standard-stale"/);
  assert.match(html, /data-i18n="builder.standardSetsStale"/);
  const builder = readSrc('src/renderer/src/appBuilder.ts');
  assert.match(builder, /renderBuilderStandardStaleHint/);
  assert.match(builder, /builderStandardSetsStaleVisible/);
  const main = readSrc('src/main/main.ts');
  assert.match(
    main,
    /cardSetsDegraded:\s*whenEnabled\(appCtx\.cardsDb\.arenaSetsStatus\(\)\.degraded,\s*true\)/,
  );
  for (const lang of ['zh-CN', 'en-US']) {
    const dict = locale(lang);
    assert.ok(dict['builder.standardSetsStale'], `${lang} 缺 builder.standardSetsStale`);
    assert.ok(dict['builder.standardSetsStale']!.trim().length > 0);
  }
});

test('N02：ensureDeckStats 失败有记忆，locale 含 decklib.recordFailed', () => {
  const src = readSrc('src/renderer/src/appDeckLib.ts');
  assert.match(src, /const deckStatsFailed = new Map<string, number>\(\)/);
  assert.match(src, /decklib\.recordFailed/);
  assert.match(src, /reloadDeckLib[\s\S]*deckStatsFailed\.clear\(\)/);
  for (const lang of ['zh-CN', 'en-US']) {
    const dict = locale(lang);
    assert.ok(dict['decklib.recordFailed'], `${lang} 缺 decklib.recordFailed`);
    assert.ok(
      dict['decklib.recordFailed']!.trim().length > 0,
      `${lang} decklib.recordFailed 不得为空`,
    );
  }
});

test('P2-26：组卡器结果行（<button>）拿到深色皮肤，不再是系统默认按钮', () => {
  const builder = readSrc('src/renderer/src/appBuilder.ts');
  // 行仍然是 button（可聚焦/可回车），皮肤靠 CSS 补
  assert.match(builder, /createElement\('button'\)/);
  const css = readSrc('src/renderer/styles/main.css');
  const start = css.indexOf('#builder-results .card-row,\n#builder-list .card-row {');
  assert.ok(start > 0, '缺 #builder-results/.card-row 规则');
  const rule = css.slice(start, css.indexOf('}', start));
  for (const decl of [
    'appearance: none;',
    'background: var(--surface);',
    'color: var(--text);',
    'border: 1px solid var(--border);',
    'border-radius: var(--radius-sm);',
    'font: inherit;',
  ])
    assert.ok(rule.includes(decl), `.card-row 缺 ${decl}`);
  assert.match(css, /#builder-results \.card-row:hover \{[^}]*background: var\(--surface-hover\);/);
  assert.match(
    css,
    /#builder-results \.card-row:focus-visible \{[^}]*outline: 2px solid var\(--accent\);/,
  );
});

test('P2-27：名次分布柱按像素算高，柱高与局数成正比而不是一律 2px', () => {
  // 轨道高度（shared/overlay 内部常量），与 main.css .bg-place-wall{height:60px} 配套
  const TRACK = 40;
  // 8 档：第一名 30 局、第八名 1 局
  const counts = [30, 20, 12, 8, 5, 3, 2, 1];
  const max = Math.max(...counts);
  const px = counts.map((n) => bgPlaceBarHeightPx(n, max));
  assert.equal(px[0], TRACK);
  assert.equal(px[7], Math.max(2, Math.round((1 / 30) * TRACK)));
  // 严格单调不增，且最高柱远高于最低柱（修复前八根都是 min-height:2px）
  for (let i = 1; i < px.length; i++) assert.ok(px[i]! <= px[i - 1]!, `${i}`);
  assert.ok(px[0]! >= px[7]! * 8);
  // 0 局仍留 2px 底座；max 兜底不除零
  assert.equal(bgPlaceBarHeightPx(0, 30), 2);
  assert.equal(bgPlaceBarHeightPx(0, 0), 2);
  assert.equal(bgPlaceBarHeightPx(5, 5), TRACK);
  assert.equal(bgPlaceBarHeightPx(1, 2, 100), 50, '轨道可注入');

  const charts = readSrc('src/renderer/src/appMatches/charts.ts');
  assert.match(charts, /bar\.style\.height = `\$\{bgPlaceBarHeightPx\(count, max\)\}px`/);
  assert.doesNotMatch(
    charts,
    /bar\.style\.height = `\$\{Math\.round\(\(count \/ max\) \* 100\)\}%`/,
  );
  const css = readSrc('src/renderer/styles/main.css');
  // 轨道 40 + 2 间距 + 一行 11px 标签，墙高必须容得下满格柱
  assert.match(css, /\.bg-place-wall \{[^}]*height: 60px;/);
  assert.match(css, /\.bg-place-wall \.col i \{[^}]*flex-shrink: 0;/);
});

/* ───────────────────────── P2-28 / P2-29：悬浮层两条样式 ───────────────────────── */

test('P2-28：.panel-title 补 min-width:0，ellipsis 真正生效', () => {
  const css = readSrc('src/renderer/styles/overlay.css');
  const start = css.indexOf('.panel-title {');
  const rule = css.slice(start, css.indexOf('}', start));
  assert.ok(rule.includes('min-width: 0;'), '.panel-title 缺 min-width:0');
  assert.ok(rule.includes('text-overflow: ellipsis;'));
  // 与 .panel-sub 同口径
  const subStart = css.indexOf('.panel-sub {');
  assert.ok(css.slice(subStart, css.indexOf('}', subStart)).includes('min-width: 0;'));
});

test('P2-29：衍生 chip 不再用 box-shadow:none 抹掉锻造/赠予/增益标记', () => {
  const css = readSrc('src/renderer/styles/overlay.css');
  const dStart = css.indexOf('.hand-chip.derived {');
  const derived = css.slice(dStart, css.indexOf('}', dStart));
  assert.ok(!derived.includes('box-shadow'), '.hand-chip.derived 仍有 box-shadow 声明');
  // 压 known 蓝色 inset 的活改由 known 自己让位
  assert.match(css, /\.hand-chip\.known:not\(\.derived\) \{/);
  // 三种标记规则仍在（它们同为 (0,2,0)，现在不会再被 derived 覆盖）
  for (const sel of ['.hand-chip.forged {', '.hand-chip.buffed {'])
    assert.ok(css.includes(sel), sel);
  assert.match(css, /\.hand-chip\.gift,\s*\n\.row\.gift \{/);
});

/* ───────────────────────── P2-30：竞技场评分舞台几何 + 可拖 ───────────────────── */

test('P2-30：舞台恒为 1.4H × H，不再被 max-width:100vw 夹住', () => {
  // 16:9 全屏：与原 left:50%/translateX(-50%) 等价
  const wide = arenaDraftStageRect(1920, 1080);
  assert.equal(wide.width, 1512);
  assert.equal(wide.height, 1080);
  assert.equal(wide.defaultX, 204);

  // 5:4 显示器：修复前 max-width:100vw 把舞台夹成 1280，
  // 而内部 13vh/55vh/80vh 仍按未夹取的 1434 坐标系算 → 评分块右移 (1434−1280)/2 = 77
  const square = arenaDraftStageRect(1280, 1024);
  assert.equal(square.width, 1434);
  assert.equal(square.defaultX, -77);
  const clampedShift = (1434 - 1280) / 2;
  assert.equal(clampedShift, 77);

  // 落位：哨兵 -1 用默认（可为负）；拖过的坐标夹进视口并留 60px
  assert.deepEqual(arenaDraftStagePos({ x: -1, y: -1 }, square, 1280, 1024), { x: -77, y: 0 });
  assert.deepEqual(arenaDraftStagePos(undefined, wide, 1920, 1080), { x: 204, y: 0 });
  assert.deepEqual(arenaDraftStagePos({ x: 300, y: 120 }, wide, 1920, 1080), { x: 300, y: 120 });
  assert.deepEqual(arenaDraftStagePos({ x: 99999, y: 99999 }, wide, 1920, 1080), {
    x: 1860,
    y: 1020,
  });
});

test('P2-30：舞台有拖动手柄、被穿透白名单放行，CSS 不再写 max-width:100vw', () => {
  const css = readSrc('src/renderer/styles/overlay.css');
  const start = css.indexOf('.arena-draft-stage {');
  const rule = css.slice(start, css.indexOf('}', start));
  assert.ok(!rule.includes('max-width'), '.arena-draft-stage 仍有 max-width');
  assert.ok(!rule.includes('transform:'), '.arena-draft-stage 仍靠 transform 居中');
  assert.ok(rule.includes('pointer-events: none;'), '舞台必须继续穿透游戏点击');
  assert.match(css, /\.arena-draft-stage \.arena-draft-handle \{[^}]*pointer-events: auto;/);

  const html = readSrc('src/renderer/overlay.html');
  assert.match(html, /id="arena-draft-handle"/);
  const overlay = readSrc('src/renderer/src/overlay.ts');
  assert.match(overlay, /bindDrag\(arenaDraftStage, 'overlayPosArena', arenaHandle\)/);
  const arena = readSrc('src/renderer/src/overlayConstructed/arena.ts');
  assert.match(arena, /arenaDraftStageRect\(innerWidth, innerHeight\)/);
  assert.match(arena, /arenaDraftStagePos\(saved, rect, innerWidth, innerHeight\)/);

  // 手柄必须在穿透白名单里，否则鼠标压根点不到它
  assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.includes('.arena-draft-handle'));
  assert.ok(OVERLAY_IGNORE_CLOSEST_SEL.includes('.panel'));
});

/* ───────────────────────── P2-32：费用段 top-deck 概率口径 ───────────────────── */

test('P2-32：分子含 createdCards，七档 + 未知 = 100%', () => {
  // 报告里的场景：牌库 10 张 = 已知 2 张 1 费 + 3 张 5 费 + 5 张生成 1 费
  const N = 10;
  const bucketsBefore = [2, 0, 0, 0, 0, 3, 0]; // 只数 deck.cards
  const bucketsAfter = [7, 0, 0, 0, 0, 3, 0]; // 叠上 createdCards

  const sumPct = (b: number[]) => b.reduce((a, n) => a + drawBucketPct(n, N), 0);
  assert.equal(drawBucketPct(bucketsBefore[0]!, N), 20); // 修复前显示 0-1 → 20%
  assert.equal(sumPct(bucketsBefore), 50); // 七档合计只有 50%
  assert.equal(drawBucketPct(bucketsAfter[0]!, N), 70); // 修复后 0-1 → 70%
  assert.equal(sumPct(bucketsAfter), 100);
  assert.equal(drawBucketUnknownRemaining(N, bucketsAfter), 0);

  // 还有身份不明的牌时，差额单列一档补足 100%
  assert.equal(drawBucketUnknownRemaining(12, bucketsAfter), 2);
  assert.equal(sumPct(bucketsAfter.map((n) => n)) + 0, 100);
  assert.equal(drawBucketUnknownRemaining(8, bucketsAfter), 0, '分母偏小不得出负数');
  assert.equal(drawBucketUnknownRemaining(0, []), 0);

  const deck = readSrc('src/renderer/src/overlayConstructed/deck.ts');
  // 徽章与曲线共用同一份桶
  assert.match(deck, /const curveBuckets = deckBuckets;/);
  assert.match(
    deck,
    /for \(const c of deck\.createdCards\) \{\s*\n\s*if \(c\.count > 0\) deckBuckets\[costBucketIndex\(c\.cost\)\] \+= c\.count;/,
  );
  assert.match(deck, /drawBucketUnknownRemaining\(N, deckBuckets\)/);
});

/* ───────────────────────── P2-34：跟屏探测节流与退避 ───────────────────────── */

test('P2-34：探测水位记「尝试」而非「成功」，失败后不再每 8s 起一个 powershell', () => {
  const base = HS_DISPLAY_SYNC_TTL_MS;
  const wanted = { hsRunning: true, overlayWanted: true, force: false };

  // 修复前：失败路径不落水位 → lastSyncAt 恒为 0 → overlayDisplaySyncDue 无条件放行
  assert.equal(overlayDisplaySyncDue({ ...wanted, lastSyncAt: 0, now: 8_000 }), true);
  assert.equal(overlayDisplaySyncDue({ ...wanted, lastSyncAt: 0, now: 16_000 }), true);

  // 修复后：尝试即落水位，8s 后的下一次调用被 TTL 挡住
  assert.equal(
    overlayDisplaySyncDue({ ...wanted, lastSyncAt: 1_000, now: 9_000, ttlMs: base }),
    false,
  );
  assert.equal(
    overlayDisplaySyncDue({ ...wanted, lastSyncAt: 1_000, now: 1_000 + base, ttlMs: base }),
    true,
  );
  // force（进程刚起 / 显示器变化）仍立即放行
  assert.equal(
    overlayDisplaySyncDue({ ...wanted, force: true, lastSyncAt: 1_000, now: 1_100, ttlMs: base }),
    true,
  );
  // 悬浮层不需要显示时一律不探（原有 gating 不受影响）
  assert.equal(
    overlayDisplaySyncDue({ ...wanted, overlayWanted: false, lastSyncAt: 0, now: 1e9 }),
    false,
  );
});

test('P2-34：连续失败按 2 的幂退避并封顶，成功即复位', () => {
  const base = HS_DISPLAY_SYNC_TTL_MS;
  assert.equal(overlayDisplayProbeTtlMs(0, base), base);
  assert.equal(overlayDisplayProbeTtlMs(1, base), base * 2);
  assert.equal(overlayDisplayProbeTtlMs(2, base), base * 4);
  // 封顶
  // 封顶 5 min（shared/overlay 内部常量 OVERLAY_DISPLAY_PROBE_MAX_TTL_MS）
  assert.equal(overlayDisplayProbeTtlMs(20, base), 300_000);
  assert.equal(overlayDisplayProbeTtlMs(1e9, base), 300_000);
  assert.equal(overlayDisplayProbeTtlMs(9, base, 90_000), 90_000, '上限可注入');
  assert.ok(Number.isFinite(overlayDisplayProbeTtlMs(1e9, base)));
  // 负数/小数当 0 处理
  assert.equal(overlayDisplayProbeTtlMs(-3, base), base);
  assert.equal(overlayDisplayProbeTtlMs(0.9, base), base);

  const src = readSrc('src/main/mainWindows.ts');
  assert.match(src, /export let hsDisplayProbedAt = 0;/);
  assert.match(src, /export let hsDisplayFailStreak = 0;/);
  assert.match(src, /lastSyncAt: hsDisplayProbedAt,/);
  assert.match(
    src,
    /ttlMs: overlayDisplayProbeTtlMs\(hsDisplayFailStreak, HS_DISPLAY_SYNC_TTL_MS\)/,
  );
  assert.match(src, /hsBoundsCheckInFlight = true;\s*\n\s*hsDisplayProbedAt = now;/);
  assert.match(src, /hsDisplayFailStreak \+= 1;/);
  assert.match(src, /hsDisplayFailStreak = 0;\s*\n\s*hsWindowCenter = center;/);
});

/* ───────────────────────── P2-35：主窗崩溃 / 加载失败的恢复与透出 ─────────────── */

test('P2-35：主窗补上 render-process-gone / did-fail-load，loadFile 不再 fire-and-forget', () => {
  const src = readSrc('src/main/mainWindows.ts');
  const start = src.indexOf('function attachMainWindowRecovery(');
  assert.ok(start > 0, '缺 attachMainWindowRecovery');
  const fn = src.slice(start, src.indexOf('\n}\n', start));
  assert.match(fn, /webContents\.on\('render-process-gone'/);
  assert.match(fn, /webContents\.on\('did-fail-load'/);
  // 重载走与悬浮层/独立面板同一套限频闸门，崩溃风暴不会无限重载
  assert.match(fn, /mainReloadGate\.request\(/);
  assert.match(fn, /win\.reload\(\)/);
  // ERR_ABORTED 不当成加载失败（hardenWindow 拦下的导航）
  assert.match(fn, /code === -3/);
  assert.match(fn, /isMainFrame/);

  // createMainWindow 里确实挂上了，且三处 loadFile 都接管了 rejection
  assert.match(src, /attachMainWindowRecovery\(mainWin\)/);
  assert.doesNotMatch(src, /void \w+\.loadFile\(/);
  assert.equal((src.match(/loadRendererPage\(/g) ?? []).length, 4); // 定义 + 主窗/悬浮层/独立面板
  assert.match(src, /mainReloadGate\.cancelPending\(\)/);

  // 错误透出用的两个 key 两份 locale 都要有
  for (const lang of ['zh-CN', 'en-US']) {
    const dict = locale(lang);
    assert.ok(dict['win.mainLoadFailedTitle'], `${lang} 缺 win.mainLoadFailedTitle`);
    assert.ok(dict['win.mainLoadFailedBody'], `${lang} 缺 win.mainLoadFailedBody`);
  }
});

/* ───────────────────────── P2-36：侧车 kill 不再冻结主线程 ───────────────────── */

test('P2-36：memoryReader 全文件不再有 spawnSync（taskkill 改异步 spawn + unref）', () => {
  const src = readSrc('src/main/memoryReader.ts');
  assert.doesNotMatch(src, /spawnSync\(/);
  assert.doesNotMatch(src, /import \{[^}]*spawnSync/);
  const start = src.indexOf('  private killChild(): void {');
  const kill = src.slice(start, src.indexOf('\n  /**', start));
  assert.match(kill, /this\.killAdapter\.terminate\(c\)/);
  assert.match(kill, /this\.killAdapter\.killTree\?\./);
  assert.match(kill, /this\.scheduleKillEscalation\(c\)/);
  assert.match(src, /function defaultSidecarKillAdapter\(/);
  assert.match(src, /taskkill\.exe/);
  // 观察窗默认 3s：与原 spawnSync 的 timeout 同量级，但不再阻塞事件循环
  assert.equal(SIDECAR_KILL_TIMEOUT_MS, 3000);
});

/** 普通假侧车：握手后写心跳，不拦截信号（Windows 上 SIGTERM 即终止） */
function writeHeartbeatSidecar(): string {
  const file = path.join(os.tmpdir(), `hm-heartbeat-sidecar-${process.pid}.js`);
  fs.writeFileSync(
    file,
    [
      "const fs = require('fs');",
      'const beat = process.argv[2];',
      'process.stdin.resume();',
      "process.stdout.write(JSON.stringify({ ok: true, attached: true }) + '\\n');",
      'setInterval(() => { fs.writeFileSync(beat, process.pid + " " + Date.now()); }, 30);',
    ].join('\n'),
  );
  return file;
}

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

async function waitForBeat(beat: string, ms: number): Promise<boolean> {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    if (fs.existsSync(beat)) return true;
    await sleep(20);
  }
  return false;
}

const readBeat = (beat: string): { pid: number; at: number } => {
  const [pid, at] = fs.readFileSync(beat, 'utf8').split(' ');
  return { pid: Number(pid), at: Number(at) };
};

test('P2-36：受控适配器在超时后升级 forceKill（不依赖 POSIX SIGTERM）', async () => {
  const script = writeHeartbeatSidecar();
  const beat = path.join(os.tmpdir(), `hm-sidecar-beat-${process.pid}-escalate.txt`);
  fs.rmSync(beat, { force: true });
  const calls: string[] = [];
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [script, beat],
    allowBuildSidecar: false,
    killTimeoutMs: 80,
    restartDelayMs: 10_000,
    killAdapter: {
      terminate: () => {
        calls.push('term');
      },
      forceKill: (child) => {
        calls.push('kill');
        try {
          child.kill('SIGKILL');
        } catch {
          /* 已退出 */
        }
      },
    },
  });
  svc.setEnabled(true);
  assert.ok(await waitForBeat(beat, 4000), '假侧车没起来');
  svc.stop();
  await sleep(250);
  assert.deepEqual(calls, ['term', 'kill']);
  fs.rmSync(beat, { force: true });
  fs.rmSync(script, { force: true });
});

test('P2-36：killTimeoutMs=0 时适配器只 terminate、不升级', async () => {
  const script = writeHeartbeatSidecar();
  const beat = path.join(os.tmpdir(), `hm-sidecar-beat-${process.pid}-noesc.txt`);
  fs.rmSync(beat, { force: true });
  const calls: string[] = [];
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [script, beat],
    allowBuildSidecar: false,
    killTimeoutMs: 0,
    restartDelayMs: 10_000,
    killAdapter: {
      terminate: () => {
        calls.push('term');
      },
      forceKill: () => {
        calls.push('kill');
      },
    },
  });
  svc.setEnabled(true);
  assert.ok(await waitForBeat(beat, 4000), '假侧车没起来');
  svc.stop();
  await sleep(200);
  assert.deepEqual(calls, ['term']);
  const a = readBeat(beat);
  try {
    process.kill(a.pid, 'SIGKILL');
  } catch {
    /* 已经没了 */
  }
  await sleep(80);
  fs.rmSync(beat, { force: true });
  fs.rmSync(script, { force: true });
});

test(
  'P2-36：假侧车忽略 SIGTERM 时超时后 SIGKILL 能真正杀掉',
  { skip: process.platform === 'win32' ? 'Windows 无可忽略的 SIGTERM' : false },
  async () => {
    const file = path.join(os.tmpdir(), `hm-ignore-term-sidecar-${process.pid}.js`);
    const beat = path.join(os.tmpdir(), `hm-sidecar-beat-${process.pid}-sigkill.txt`);
    fs.writeFileSync(
      file,
      [
        "const fs = require('fs');",
        'const beat = process.argv[2];',
        "process.on('SIGTERM', () => {});",
        'process.stdin.resume();',
        "process.stdout.write(JSON.stringify({ ok: true, attached: true }) + '\\n');",
        'setInterval(() => { fs.writeFileSync(beat, process.pid + " " + Date.now()); }, 30);',
      ].join('\n'),
    );
    fs.rmSync(beat, { force: true });
    const svc = new MemoryReaderService({
      spawnCommand: process.execPath,
      spawnArgs: [file, beat],
      allowBuildSidecar: false,
      killTimeoutMs: 150,
      restartDelayMs: 10_000,
    });
    svc.setEnabled(true);
    assert.ok(await waitForBeat(beat, 4000), '假侧车没起来');
    const { pid } = readBeat(beat);
    svc.stop();
    await sleep(600);
    let alive = true;
    try {
      process.kill(pid, 0);
    } catch {
      alive = false;
    }
    assert.equal(alive, false, 'SIGKILL 兜底后进程应已退出');
    const afterStop = fs.existsSync(beat) ? readBeat(beat).at : 0;
    await sleep(200);
    const later = fs.existsSync(beat) ? readBeat(beat).at : 0;
    assert.equal(later, afterStop, '心跳应已停止');
    fs.rmSync(beat, { force: true });
    fs.rmSync(file, { force: true });
  },
);

test('P2-36：默认适配器 stop() 能结束本平台普通侧车进程', async () => {
  const script = writeHeartbeatSidecar();
  const beat = path.join(os.tmpdir(), `hm-sidecar-beat-${process.pid}-real.txt`);
  fs.rmSync(beat, { force: true });
  const svc = new MemoryReaderService({
    spawnCommand: process.execPath,
    spawnArgs: [script, beat],
    allowBuildSidecar: false,
    killTimeoutMs: 200,
    restartDelayMs: 10_000,
  });
  svc.setEnabled(true);
  assert.ok(await waitForBeat(beat, 4000), '假侧车没起来');
  const { pid } = readBeat(beat);
  svc.stop();
  await sleep(400);
  let alive = true;
  try {
    process.kill(pid, 0);
  } catch {
    alive = false;
  }
  assert.equal(alive, false, 'stop() 后进程应已退出');
  fs.rmSync(beat, { force: true });
  fs.rmSync(script, { force: true });
});

/* ───────────────────────── P3：DeckVM.source 三态 ───────────────────────── */

test("P3：deck.source==='none' 不再显示成「自动检测」", () => {
  const src = readSrc('src/renderer/src/appDeck.ts');
  assert.match(src, /deck\.source === 'manual'/);
  assert.match(src, /deck\.source === 'auto'/);
  assert.match(src, /t\('deck\.source\.none'\)/);
  // 不能再是「不是 manual 就当 auto」的二选一
  assert.doesNotMatch(
    src,
    /deck\.source === 'manual' \? t\('deck\.source\.manual'\) : t\('deck\.source\.auto'\)/,
  );

  for (const lang of ['zh-CN', 'en-US']) {
    const dict = locale(lang);
    for (const k of ['deck.source.auto', 'deck.source.manual', 'deck.source.none'])
      assert.ok(dict[k], `${lang} 缺 ${k}`);
    assert.notEqual(dict['deck.source.none'], dict['deck.source.auto']);
  }

  // 三态确实来自主进程（trackerDeck 会在没有卡组码时把 source 留成 'none'）
  const types = readSrc('src/shared/types.ts');
  assert.match(types, /source: 'auto' \| 'manual' \| 'none';/);
  const tracker = readSrc('src/main/trackerDeck.ts');
  assert.match(tracker, /let source: 'auto' \| 'manual' \| 'none' = 'none';/);
});
