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
  arenaDraftStagePos,
  arenaDraftStageRect,
  handMarkersStageRect,
  migrateOverlayPixelPos,
  overlayAnchorFromPixel,
  overlayBaseScale,
  overlayEffectiveScale,
  overlayPixelFromAnchor,
  overlayRectSelector,
  resolveOverlayPanelPos,
  validOverlayAnchor,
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

/* ───────────────────────── UI-06：自动基准缩放 ───────────────────────── */

test('UI-06：自动基准 = 客户区高 / 1080，夹 0.8–2；实际缩放再乘用户倍率', () => {
  assert.equal(overlayBaseScale(1080), 1, '1080p 不变（老用户在 1080p 上看到的大小不变）');
  assert.equal(overlayBaseScale(2160), 2, '4K 翻倍，面板不再只占屏宽 7%');
  assert.equal(overlayBaseScale(4320), 2, '上限 2');
  assert.equal(overlayBaseScale(720), 0.8, '下限 0.8');
  assert.ok(Math.abs(overlayBaseScale(1440) - 4 / 3) < 1e-12);
  // 坏输入回落 1，不让面板缩成 0 或 NaN
  for (const bad of [0, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
    assert.equal(overlayBaseScale(bad), 1, String(bad));
  }
  assert.equal(overlayEffectiveScale(1.2, 1440), 1.6);
  assert.equal(overlayEffectiveScale(1, 1080), 1);
  assert.equal(overlayEffectiveScale(undefined, 2160), 2);
  assert.equal(overlayEffectiveScale(0, 1080), 1, '非法用户倍率按 1');
  // 三位小数：进 transform 与缩放指纹，不带浮点尾巴
  assert.equal(overlayEffectiveScale(1, 1000), 0.926);
});

test('UI-06：面板高度上限按缩放前坐标写；奥秘候选（vh）只吃用户倍率，不再乘自动基准', () => {
  const css = read('src/renderer/styles/overlay.css');
  const panel = ruleBody(css, '.panel');
  assert.match(panel, /max-height: calc\(82vh \/ var\(--overlay-scale, 1\)\);/);
  const secrets = ruleBody(css, '.secret-cands');
  assert.match(
    secrets,
    /--fs: calc\(1\.3vh \* var\(--overlay-font-scale, 1\) \* var\(--overlay-user-scale, 1\)\);/,
  );
  assert.doesNotMatch(secrets, /--fs:[^;]*var\(--overlay-scale/);
});

/* ───────────────────────── D-7：锚边 + 比例 ───────────────────────── */

test('D-7：同一客户区里像素 → 锚点 → 像素逐像素还原（拖完松手不跳）', () => {
  for (const [W, H] of [
    [1920, 1080],
    [2560, 1440],
    [3840, 2160],
    [1280, 800],
    [1024, 768],
  ] as const) {
    for (const x of [0, 28, 333, W / 2 - 140, W / 2 + 7, W - 308, W - 280]) {
      for (const y of [0, 110, Math.round(H * 0.47), H - 60]) {
        const pos = { x: Math.round(x), y };
        const a = overlayAnchorFromPixel(pos, 280, W, H, 'edge');
        assert.deepEqual(overlayPixelFromAnchor(a, 280, W, H), pos, `${W}x${H} @${pos.x},${pos.y}`);
        const c = overlayAnchorFromPixel(pos, 1512, W, H, 'center');
        assert.deepEqual(overlayPixelFromAnchor(c, 1512, W, H), pos, `center ${W}x${H}`);
      }
    }
  }
});

test('D-7：面板中线决定贴哪条边；x 是近边到该边的比例，y 是上缘 ÷ 客户区高', () => {
  // 1080p 默认的我方面板：右缘离屏右 28px
  assert.deepEqual(overlayAnchorFromPixel({ x: 1612, y: 110 }, 280, 1920, 1080, 'edge'), {
    h: 'right',
    x: 0.01458,
    y: 0.10185,
  });
  // 对手面板：左缘离屏左 28px
  assert.deepEqual(overlayAnchorFromPixel({ x: 28, y: 110 }, 280, 1920, 1080, 'edge'), {
    h: 'left',
    x: 0.01458,
    y: 0.10185,
  });
  // 舞台：中线相对屏中线的偏移按客户区高记（三选一舞台缺省 x=204，右移 96px）
  assert.deepEqual(overlayAnchorFromPixel({ x: 300, y: 0 }, 1512, 1920, 1080, 'center'), {
    h: 'center',
    x: 0.08889,
    y: 0,
  });
});

test('D-7：换分辨率 / 宽高比后位置仍合理——贴右仍贴右，舞台偏移随客户区高等比', () => {
  const right = overlayAnchorFromPixel({ x: 1612, y: 110 }, 280, 1920, 1080, 'edge');
  // 2560×1440（自动基准 4/3 → 屏上宽 373）：右缘离屏右 ≈ 37px，上缘 147px
  const at1440 = overlayPixelFromAnchor(right, 373, 2560, 1440);
  assert.equal(2560 - (at1440.x + 373), 37);
  assert.equal(at1440.y, 147);
  // 21:9 同高：仍贴右，不会留在屏中间
  const ultra = overlayPixelFromAnchor(right, 280, 2560, 1080);
  assert.equal(2560 - (ultra.x + 280), 37);
  // 窄屏 1280×1024：不跑出右缘
  const narrow = overlayPixelFromAnchor(right, 224, 1280, 1024);
  assert.ok(narrow.x + 224 <= 1280, `跑出右缘：${narrow.x}`);

  // 三选一舞台：1080p 上右移 96px → 1440p 上右移 128px（与游戏候选卡一起放大）
  const stage1080 = arenaDraftStageRect(1920, 1080);
  const center = overlayAnchorFromPixel({ x: 300, y: 0 }, stage1080.width, 1920, 1080, 'center');
  const stage1440 = arenaDraftStageRect(2560, 1440);
  const p = arenaDraftStagePos({ x: 300, y: 0, anchor: center }, stage1440, 2560, 1440);
  assert.equal(p.x - stage1440.defaultX, 128);
  // 对手手牌标记舞台同一口径（方形条，宽 = min(W, H)）
  const ohm = handMarkersStageRect(1920, 1080);
  const moved = overlayAnchorFromPixel(
    { x: ohm.defaultX + 54, y: 10 },
    ohm.width,
    1920,
    1080,
    'center',
  );
  const ohm1440 = handMarkersStageRect(2560, 1440);
  const q = arenaDraftStagePos({ x: 0, y: 0, anchor: moved }, ohm1440, 2560, 1440);
  assert.equal(q.x - ohm1440.defaultX, 72);
  assert.equal(q.y, 13);
});

test('D-7：坏锚点不用；解析出的负坐标不会被当成「用缺省」的哨兵', () => {
  for (const bad of [
    null,
    'right',
    { h: 'top', x: 0.1, y: 0.1 },
    { h: 'left', x: 1.2, y: 0.1 },
    { h: 'right', x: 0.1, y: -0.1 },
    { h: 'center', x: 2.5, y: 0 },
    { h: 'left', x: Number.NaN, y: 0 },
    { h: 'left', x: '0.1', y: 0 },
  ]) {
    assert.equal(validOverlayAnchor(bad), null, JSON.stringify(bad));
  }
  assert.deepEqual(validOverlayAnchor({ h: 'center', x: -0.5, y: 0.2 }), {
    h: 'center',
    x: -0.5,
    y: 0.2,
  });
  // 没有锚点：旧像素 / 哨兵原样交回
  assert.deepEqual(resolveOverlayPanelPos({ x: -1, y: -1 }, 280, 1920, 1080), { x: -1, y: -1 });
  assert.deepEqual(resolveOverlayPanelPos({ x: 40, y: 50 }, 280, 1920, 1080), { x: 40, y: 50 });
  // 面板比贴右的空间还宽：折算出负数也夹到 0，不落回缺省位置
  const tooWide = resolveOverlayPanelPos(
    { x: 0, y: 0, anchor: { h: 'right', x: 0.5, y: 0.1 } },
    700,
    1000,
    800,
  );
  assert.deepEqual(tooWide, { x: 0, y: 80 });
});

test('D-7 迁移：旧像素按当前客户区解读、先夹进视口再记锚点，原 x / y 照留给旧构建', () => {
  assert.deepEqual(migrateOverlayPixelPos({ x: 1600, y: 120 }, 280, 1920, 1080, 'edge'), {
    x: 1600,
    y: 120,
    anchor: { h: 'right', x: 0.02083, y: 0.11111 },
  });
  // 在更大的屏上存的、现在已跑出右下角：按此刻看到的（夹过的）位置记锚点——贴右、离边 0，
  // 迁移后整块回到屏内（旧版只露出 60px 的一条边）
  const off = migrateOverlayPixelPos({ x: 2400, y: 1300 }, 280, 1920, 1080, 'edge');
  assert.equal(off?.x, 2400, '原值照留');
  assert.deepEqual(off?.anchor, { h: 'right', x: 0, y: 0.94444 });
  assert.deepEqual(overlayPixelFromAnchor(off!.anchor!, 280, 1920, 1080), { x: 1640, y: 1020 });
  // 不需要迁移：没有值 / 两轴哨兵 / 一轴哨兵 / 已有锚点
  assert.equal(migrateOverlayPixelPos(undefined, 280, 1920, 1080, 'edge'), null);
  assert.equal(migrateOverlayPixelPos({ x: -1, y: -1 }, 280, 1920, 1080, 'edge'), null);
  assert.equal(migrateOverlayPixelPos({ x: 300, y: -1 }, 280, 1920, 1080, 'edge'), null);
  assert.equal(
    migrateOverlayPixelPos(
      { x: 300, y: 40, anchor: { h: 'left', x: 0.15625, y: 0.03704 } },
      280,
      1920,
      1080,
      'edge',
    ),
    null,
  );
  // 舞台类按 center 口径迁移
  const stage = migrateOverlayPixelPos({ x: 300, y: 0 }, 1512, 1920, 1080, 'center');
  assert.deepEqual(stage?.anchor, { h: 'center', x: 0.08889, y: 0 });
});
