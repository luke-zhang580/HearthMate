/**
 * WP-3A（悬浮层交互与落位）的纯函数与样式锁。
 *
 * 逻辑部分（命中矩形选择器、锚边 + 比例位置与旧像素迁移、自动基准缩放、默认落位与避让带、
 * 对手手牌标记的密排）都是 src/shared/overlay/geometry.ts 里的纯函数，这里逐条锁数值；
 * 窗口 API 测不到的部分（Alt 键态、真实 DPI、与游戏画面的对位）写在交付报告的真机复核项里。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  OVERLAY_DRAG_HANDLE_SELS,
  OVERLAY_HOVER_CONTAINERS,
  OVERLAY_IGNORE_CLOSEST_SEL,
  overlayRectSelector,
} from '../shared/overlay/geometry';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');

/** 取某条选择器（从行首起精确匹配，免得命中 `.a .b {` 里的 `.b {`）后的规则体 */
function ruleBody(css: string, selectorLine: string): string {
  const at = css.indexOf(`\n${selectorLine} {`);
  assert.ok(at >= 0, `样式里找不到 ${selectorLine}`);
  return css.slice(at, css.indexOf('}', at));
}

/* ───────────────────────── D-8：锁定态拖柄 ───────────────────────── */

test('D-8：锁定态命中矩形选择器去掉三枚拖柄，其余照报；未锁定原样', () => {
  assert.equal(overlayRectSelector(false), OVERLAY_IGNORE_CLOSEST_SEL);
  const all = OVERLAY_IGNORE_CLOSEST_SEL.split(',').map((s) => s.trim());
  const locked = overlayRectSelector(true)
    .split(',')
    .map((s) => s.trim());
  assert.equal(OVERLAY_DRAG_HANDLE_SELS.length, 3);
  for (const h of OVERLAY_DRAG_HANDLE_SELS) {
    assert.ok(all.includes(h), `${h} 必须在白名单里（否则解锁态拖不动）`);
    assert.ok(!locked.includes(h), `锁定态仍上报 ${h}`);
  }
  // 锁定时宿主只在按住 Alt 时看这些矩形（D-12）：面板、奥秘候选列表、手牌胶囊都得留着
  for (const keep of ['.panel', '.secret-cands-list', '.ohm-chips .ohm-chip']) {
    assert.ok(locked.includes(keep), `锁定态不该剔掉 ${keep}`);
  }
  assert.equal(locked.length, all.length - OVERLAY_DRAG_HANDLE_SELS.length);
});

test('D-8：锁定态三枚拖柄淡出且不接指针、拉伸把手收起；Alt 临时交互给面板描边', () => {
  const css = read('src/renderer/styles/overlay.css');
  const hidden = ruleBody(
    css,
    "html[data-locked='true'] .arena-draft-stage .arena-draft-handle,\nhtml[data-locked='true'] .mulligan-stage .mulligan-handle,\nhtml[data-locked='true'] .ohm-stage .ohm-handle",
  );
  assert.match(hidden, /opacity: 0;/);
  assert.match(hidden, /pointer-events: none;/);
  // 每一枚拖柄都要有对应的锁定态隐藏规则（与命中矩形那一侧同一张表）
  for (const h of OVERLAY_DRAG_HANDLE_SELS) {
    assert.ok(hidden.includes(` ${h}`), `缺 ${h} 的锁定态隐藏规则`);
  }
  assert.match(ruleBody(css, "html[data-locked='true'] .panel > .resize-grip"), /display: none;/);
  assert.match(
    ruleBody(css, "html[data-peek='true'] .panel:not(.streamer-mask)"),
    /outline: 1px solid var\(--hm-accent-line\);/,
  );
});

/* ───────────────────────── D1-02：悬停容器可达 ───────────────────────── */

test('D1-02：每个悬停容器的锚点都够得着——可命中块在白名单里、CSS 放开，overlay.ts 按表挂', () => {
  const html = read('src/renderer/overlay.html');
  const css = read('src/renderer/styles/overlay.css');
  const overlay = read('src/renderer/src/overlay.ts');
  const white = OVERLAY_IGNORE_CLOSEST_SEL.split(',').map((s) => s.trim());
  assert.ok(OVERLAY_HOVER_CONTAINERS.length >= 6, '扫描面非空');
  for (const { container, hit, reach } of OVERLAY_HOVER_CONTAINERS) {
    assert.match(container, /^#[a-z-]+$/);
    assert.ok(html.includes(`id="${container.slice(1)}"`), `overlay.html 缺 ${container}`);
    // 「仅内存悬停」的容器不许假装能被指针悬停：不做以下两条
    if (reach === 'memory') continue;
    assert.ok(
      white.includes(hit),
      `${container} 的可命中块 ${hit} 不在命中白名单里：光标压上去照样穿透`,
    );
    // 面板整块可命中（CSS 缺省 pointer-events: auto）
    if (hit === '.panel') continue;
    // 舞台类整块 pointer-events: none，只有 hit 这一小块放开
    assert.match(ruleBody(css, hit), /pointer-events: auto;/, `${hit} 没放开 pointer-events`);
  }
  // 调度舞台必须登记成「指针可达」：D1-02 之前它是一条永远触发不了的死绑定
  const mull = OVERLAY_HOVER_CONTAINERS.find((h) => h.container === '#mulligan-options');
  assert.deepEqual(mull, {
    container: '#mulligan-options',
    hit: '.mulligan-card-stats',
    reach: 'pointer',
  });
  // 按表挂，不再逐个手写（手写那版把死绑定挂上去了，还有源码锁护着）
  assert.match(overlay, /for \(const \{ container \} of OVERLAY_HOVER_CONTAINERS\)/);
  assert.ok(!overlay.includes('bindHoverContainer($('), 'overlay.ts 又出现了表外的悬停容器');
});
