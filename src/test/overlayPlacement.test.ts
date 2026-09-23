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
  OVERLAY_IGNORE_CLOSEST_SEL,
  overlayRectSelector,
} from '../shared/overlay/geometry';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');

/** 取某条选择器（整行精确匹配）后的规则体 */
function ruleBody(css: string, selectorLine: string): string {
  const at = css.indexOf(`${selectorLine} {`);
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
