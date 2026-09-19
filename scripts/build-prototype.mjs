/**
 * 把 docs/ui-design/prototype/boards/*.html 的画板片段装配成一份可交互的高保真原型
 * （单文件 HTML，输出到同目录 prototype.html）。
 * 外壳沿用 HearthMate 自己的 src/renderer/styles/*.css 与 src/renderer/icons.svg ——
 * 原型和产品必须是同一套设计系统，改了令牌，原型跟着变。
 *
 *   node scripts/build-prototype.mjs
 */
import { readFileSync, writeFileSync, readdirSync } from 'node:fs';
import path from 'node:path';

import { fileURLToPath } from 'node:url';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const HERE = path.join(REPO, 'docs/ui-design/prototype');
const PROTO = path.join(HERE, 'boards');

// 画板同时画主窗与悬浮层，三份都要：组件层已按宿主拆成 components-main / components-overlay，
// 单读 tokens.css 会让原型只剩裸令牌。顺序与两个宿主的 <link> 一致。
const tokens = ['tokens.css', 'components-main.css', 'components-overlay.css']
  .map((f) => readFileSync(path.join(REPO, 'src/renderer/styles', f), 'utf8'))
  .join('\n');
const sprite = readFileSync(path.join(REPO, 'src/renderer/icons.svg'), 'utf8');

/** 片段按文件名排序 = 按画板编号排序（F01 … O01 … S … C01） */
const files = readdirSync(PROTO)
  .filter((f) => f.endsWith('.html'))
  .sort();

const screens = [];
for (const file of files) {
  const raw = readFileSync(path.join(PROTO, file), 'utf8');
  const m = /<section\b([^>]*)>/.exec(raw);
  if (!m) {
    console.warn(`跳过 ${file}：没有 <section>`);
    continue;
  }
  const attrs = m[1];
  const id = /id="([^"]+)"/.exec(attrs)?.[1] ?? '';
  const title = /data-title="([^"]+)"/.exec(attrs)?.[1] ?? file;
  const group = /data-group="([^"]+)"/.exec(attrs)?.[1] ?? 'Flows';
  screens.push({ file, id, title, group, html: namespaceIds(raw.trim(), id) });
}

/**
 * 12 块画板拼进同一份文档，各自照抄了真实界面的 id（#app / #sidebar / #content …），
 * 直接拼会得到十来个重复 id。装配时按画板前缀重命名，并同步改掉引用它们的
 * `for=` / `href="#…"` / `aria-labelledby` 等属性。
 * 两处不改：画板本身那个 `<section id>`（外层 rail 按它定位），以及 `#i-*` 雪碧图引用。
 */
function namespaceIds(html, board) {
  const head = /<section\b[^>]*>/.exec(html)?.[0] ?? '';
  const rest = html.slice(head.length);
  const own = new Set();
  for (const m of rest.matchAll(/\bid="([^"]+)"/g)) own.add(m[1]);
  if (!own.size) return html;
  const rename = (v) => (own.has(v) ? `${board}--${v}` : v);
  const body = rest
    .replace(/\bid="([^"]+)"/g, (_, v) => `id="${rename(v)}"`)
    .replace(
      /\b(for|form|list|aria-labelledby|aria-describedby|aria-controls|aria-owns)="([^"]+)"/g,
      (all, attr, v) => {
        const next = v.split(/\s+/).map(rename).join(' ');
        return next === v ? all : `${attr}="${next}"`;
      },
    )
    // href="#i-*" 是雪碧图引用，必须原样；其余页内锚点跟着改名
    .replace(/\bhref="#([^"]+)"/g, (all, v) => (v.startsWith('i-') ? all : `href="#${rename(v)}"`));
  return head + body;
}

const GROUP_ORDER = ['Flows', 'Overlay', 'Skin', 'Components'];
const GROUP_LABEL = {
  Flows: '主窗流程',
  Overlay: '游戏内悬浮层',
  Skin: '皮肤',
  Components: '组件与令牌',
};
screens.sort(
  (a, b) =>
    GROUP_ORDER.indexOf(a.group) - GROUP_ORDER.indexOf(b.group) || a.file.localeCompare(b.file),
);

/**
 * 画板编号 + 名字。
 * 编号优先取 data-title 里的前缀（作者可能写成「F-07 + F-08 …」这种合并板），
 * 没写就从文件名推（F08-feedback.html → F-08）；名字去掉前缀后的部分。
 */
function split(title, file) {
  const m = /^([A-Z]-?\d{2}(?:\s*\+\s*[A-Z]?-?\d{2})*)\s*[·:—-]?\s+(.*)$/.exec(title);
  if (m) return { code: m[1].replace(/\s+/g, '').replace(/([A-Z])(\d)/g, '$1-$2'), name: m[2] };
  const f = /^([A-Z])(\d{2})/.exec(file);
  return { code: f ? `${f[1]}-${f[2]}` : '', name: title };
}

const rail = GROUP_ORDER.filter((g) => screens.some((s) => s.group === g))
  .map((g) => {
    const items = screens
      .filter((s) => s.group === g)
      .map((s) => {
        const { code, name } = split(s.title, s.file);
        return `        <button type="button" class="board" data-target="${s.id}">
          <span class="code">${code || '—'}</span><span class="nm">${name}</span>
        </button>`;
      })
      .join('\n');
    return `      <div class="rail-group">
        <h2>${GROUP_LABEL[g]}</h2>
${items}
      </div>`;
  })
  .join('\n');

const boards = screens
  .map((s) => {
    const { code, name } = split(s.title, s.file);
    return `    <article class="board-slot" id="slot-${s.id}" data-code="${code}" data-name="${name}">
      <div class="artboard">
${s.html}
      </div>
    </article>`;
  })
  .join('\n');

const html = `<title>HearthMate 界面原型</title>
<style>
${tokens}

/* ─────────────────────────────────────────────────────────────
   原型外壳。刻意只用产品自己的 --hm-* 令牌：原型与成品必须是
   同一套设计系统，外壳换一套配色就等于在评审里引入了噪声。
   深色单主题 —— 这是一个叠在游戏画面上的工具，浅色是它的
   「象牙」皮肤预设（见 S 组画板），不是宿主主题。
   ───────────────────────────────────────────────────────────── */
:root {
  --shell-rail: 232px;
  --shell-bar: 52px;
  --shell-canvas: #0d0d0f;            /* 画布底：比 --hm-base 再暗一档，让画板浮起来 */
}
html, body { height: 100%; }
body {
  margin: 0;
  background: var(--hm-base);
  color: var(--hm-text);
  font-family: var(--hm-font);
  overflow: hidden;
}
#shell { display: grid; grid-template-columns: var(--shell-rail) minmax(0, 1fr); height: 100vh; }

/* ---- 左栏：画板目录 ---- */
#rail {
  background: var(--hm-base-sidebar);
  border-right: 1px solid var(--hm-line);
  display: flex; flex-direction: column; min-height: 0;
}
#rail header { padding: 16px 14px 12px; border-bottom: 1px solid var(--hm-line); }
#rail .brand { display: flex; align-items: center; gap: 8px; }
#rail .brand .logo-gem {
  width: 22px; height: 22px; border-radius: var(--hm-radius-sm);
  background: var(--hm-accent-soft); border: 1px solid var(--hm-accent-line);
  display: grid; place-items: center; color: var(--hm-accent); flex: none;
}
#rail .brand b { font: 600 13px/1 var(--hm-font); }
#rail .sub { margin-top: 6px; font: 400 11px/16px var(--hm-font); color: var(--hm-text-3); }
#rail .scroll { overflow-y: auto; padding: 8px; flex: 1; min-height: 0; }
.rail-group + .rail-group { margin-top: 14px; }
.rail-group h2 {
  margin: 0 0 6px; padding: 0 6px;
  font: 500 11px/14px var(--hm-font); letter-spacing: .04em; color: var(--hm-text-3);
}
.board {
  display: grid; grid-template-columns: 34px minmax(0, 1fr); align-items: center; gap: 8px;
  width: 100%; padding: 7px 8px; border: 0; border-radius: var(--hm-radius-sm);
  background: transparent; color: var(--hm-text-2); text-align: left; cursor: pointer;
  font: 500 12px/16px var(--hm-font);
  transition: background var(--hm-motion-fast) ease, color var(--hm-motion-fast) ease;
}
.board:hover { background: var(--hm-surface-hover); color: var(--hm-text); }
.board[aria-current="true"] { background: var(--hm-surface-active); color: var(--hm-text); }
.board .code {
  font: 600 10px/14px var(--hm-font-num); letter-spacing: .04em;
  color: var(--hm-text-3); font-variant-numeric: tabular-nums;
}
.board[aria-current="true"] .code { color: var(--hm-accent-text); }
.board .nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* ---- 右侧：画板视口 ---- */
#stage { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--shell-canvas); }
#bar {
  height: var(--shell-bar); flex: none;
  display: flex; align-items: center; gap: 12px; padding: 0 16px;
  background: var(--hm-base-elevated); border-bottom: 1px solid var(--hm-line);
}
#bar .code {
  font: 600 11px/1 var(--hm-font-num); letter-spacing: .06em;
  padding: 4px 7px; border-radius: var(--hm-radius-xs);
  background: var(--hm-accent-soft); color: var(--hm-accent-text);
  font-variant-numeric: tabular-nums; flex: none;
}
#bar .name { font: 600 14px/1 var(--hm-font); }
#bar .dims {
  font: 500 11px/1 var(--hm-font-num); color: var(--hm-text-3);
  font-variant-numeric: tabular-nums;
}
#bar .spacer { flex: 1; }
#bar .zoom { display: flex; align-items: center; gap: 2px; padding: 2px;
  background: var(--hm-surface-3); border-radius: var(--hm-radius-sm); }
#bar .zoom button {
  border: 0; background: transparent; color: var(--hm-text-2); cursor: pointer;
  font: 500 11px/1 var(--hm-font); padding: 6px 9px; border-radius: var(--hm-radius-xs);
  font-variant-numeric: tabular-nums;
}
#bar .zoom button[aria-pressed="true"] { background: var(--hm-base-elevated); color: var(--hm-text); box-shadow: var(--hm-shadow-1); }
#bar .zoom button:hover { color: var(--hm-text); }
#bar .hint { font: 400 11px/1 var(--hm-font); color: var(--hm-text-3); }

#viewport { flex: 1; min-height: 0; overflow: auto; padding: 24px; }
.board-slot { display: none; }
.board-slot.active { display: block; width: max-content; margin: 0 auto; }
/* 画板本体：1px 描边 + 投影，像素尺寸由片段自己决定，外壳只负责缩放 */
.artboard {
  transform-origin: top left;
  border: 1px solid var(--hm-line-strong);
  border-radius: var(--hm-radius-lg);
  overflow: hidden;
  box-shadow: var(--hm-shadow-2);
  background: var(--hm-base);
  width: max-content;
}
.artboard > .screen { display: block; }
/* 片段自带的「状态条」说明保持在画板内，不参与外壳布局 */

@media (max-width: 720px) {
  :root { --shell-rail: 0px; }
  #shell { grid-template-columns: minmax(0, 1fr); }
  #rail { display: none; }
  #bar { flex-wrap: wrap; height: auto; padding-block: 8px; gap: 8px; }
  #viewport { padding: 12px 16px; }
}
@media (prefers-reduced-motion: reduce) {
  * { transition-duration: 0ms !important; animation-duration: 0ms !important; }
}
</style>

${sprite}

<div id="shell">
  <nav id="rail">
    <header>
      <div class="brand">
        <span class="logo-gem"><svg class="ic sm" aria-hidden="true"><use href="#i-deck"></use></svg></span>
        <b>HearthMate 界面原型</b>
      </div>
      <p class="sub">FINAL-SPEC v1.1 · ${screens.length} 块画板 · 令牌与图标取自产品源码</p>
    </header>
    <div class="scroll">
${rail}
    </div>
  </nav>

  <main id="stage">
    <div id="bar">
      <span class="code" id="bar-code">F-01</span>
      <span class="name" id="bar-name">状态页</span>
      <span class="dims" id="bar-dims">—</span>
      <span class="spacer"></span>
      <span class="hint">缩放</span>
      <div class="zoom" id="zoom" role="group" aria-label="缩放">
        <button type="button" data-zoom="fit" aria-pressed="true">适应宽度</button>
        <button type="button" data-zoom="1" aria-pressed="false">100%</button>
        <button type="button" data-zoom="0.75" aria-pressed="false">75%</button>
        <button type="button" data-zoom="0.5" aria-pressed="false">50%</button>
      </div>
    </div>
    <div id="viewport">
${boards}
    </div>
  </main>
</div>

<script>
(function () {
  var slots = Array.prototype.slice.call(document.querySelectorAll('.board-slot'));
  var buttons = Array.prototype.slice.call(document.querySelectorAll('.board'));
  var viewport = document.getElementById('viewport');
  var barCode = document.getElementById('bar-code');
  var barName = document.getElementById('bar-name');
  var barDims = document.getElementById('bar-dims');
  var zoomBox = document.getElementById('zoom');
  var mode = 'fit';
  var current = slots[0];

  function naturalSize(slot) {
    var art = slot.querySelector('.artboard');
    var prev = art.style.transform;
    art.style.transform = 'none';
    var w = art.scrollWidth, h = art.scrollHeight;
    art.style.transform = prev;
    return { w: w, h: h };
  }

  function layout() {
    if (!current) return;
    var art = current.querySelector('.artboard');
    var size = naturalSize(current);
    var avail = viewport.clientWidth - 48;
    var scale = mode === 'fit' ? Math.min(1, avail / size.w) : parseFloat(mode);
    art.style.transform = 'scale(' + scale + ')';
    // 缩放不改变布局盒，父级要手动补回占位，否则滚动条算不对
    current.style.width = Math.ceil(size.w * scale) + 'px';
    current.style.height = Math.ceil(size.h * scale) + 'px';
    barDims.textContent = size.w + ' × ' + size.h + ' px · ' + Math.round(scale * 100) + '%';
  }

  function show(id) {
    slots.forEach(function (s) { s.classList.toggle('active', s.id === 'slot-' + id); });
    buttons.forEach(function (b) { b.setAttribute('aria-current', String(b.dataset.target === id)); });
    current = document.getElementById('slot-' + id);
    if (!current) return;
    barCode.textContent = current.dataset.code || '—';
    barName.textContent = current.dataset.name || '';
    viewport.scrollTop = 0;
    viewport.scrollLeft = 0;
    layout();
    if (history.replaceState) history.replaceState(null, '', '#' + id);
  }

  buttons.forEach(function (b) {
    b.addEventListener('click', function () { show(b.dataset.target); });
  });

  zoomBox.addEventListener('click', function (e) {
    var btn = e.target.closest('button[data-zoom]');
    if (!btn) return;
    mode = btn.dataset.zoom;
    Array.prototype.forEach.call(zoomBox.querySelectorAll('button'), function (b) {
      b.setAttribute('aria-pressed', String(b === btn));
    });
    layout();
  });

  // ← / → 在画板间移动，和设计画布的习惯一致
  document.addEventListener('keydown', function (e) {
    if (e.target && /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName)) return;
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    var i = buttons.findIndex(function (b) { return b.getAttribute('aria-current') === 'true'; });
    if (i < 0) return;
    var next = buttons[i + (e.key === 'ArrowRight' ? 1 : -1)];
    if (next) { next.focus(); show(next.dataset.target); }
  });

  window.addEventListener('resize', layout);

  var initial = (location.hash || '').slice(1);
  show(slots.some(function (s) { return s.id === 'slot-' + initial; }) ? initial : buttons[0].dataset.target);
})();
</script>
`;

const out = path.join(HERE, 'prototype.html');
writeFileSync(out, html);
console.log(`装配完成：${screens.length} 块画板 → ${out}（${(html.length / 1024).toFixed(0)} KB）`);
for (const s of screens) console.log(`  ${s.group.padEnd(11)} ${s.title}`);
