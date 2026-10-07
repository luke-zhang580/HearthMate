/**
 * 第五波（r7）悬浮层包的模块级用例：几何纯函数、样式层叠与令牌对比度、文案。
 * 入口接线类的用例在 overlayR7Dom.test.ts（入口是页级单例，一个入口一个文件）；拥挤态手牌标记在
 * overlayOppHandDenseDom.test.ts；需要真实排版的几何另在 scripts/cascade-smoke（IR2-F-02 / 03 / 04 / 05 / 06）。
 *
 * 样式断言走 fixtures/cssCascade（按宿主 HTML 的样式表顺序求层叠胜出值、展开 var()），断言「谁赢了 /
 * 解析成什么字面值」，不量尺寸。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom, type DomContext } from './fixtures/dom';
import {
  hostSheets,
  inheritedValue,
  loadRules,
  resolveVars,
  usedValue,
  winning,
  type CascadeEnv,
} from './fixtures/cssCascade';
import {
  arenaDraftStagePos,
  arenaDraftStageRect,
  bodyZoomFit,
  bodyZoomRefit,
  measureVisibleSpan,
  mulliganStatsRects,
  overlayAvoidZones,
  overlayDefaultPanelPos,
  overlayEdgeGap,
  overlayEffectiveScale,
  overlayPanelTopAvoiding,
  overlayStageScale,
  secretCandsPlacement,
} from '../shared/overlay/geometry';
import {
  contrast,
  deriveSimple,
  over,
  parseColor,
  PRESET_IDS,
  skinToCssVars,
  SKIN_SETTING_DEFAULTS,
} from '../shared/skin';
import type { SkinSettings } from '../shared/skin';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const locale = (lang: 'zh-CN' | 'en-US'): Record<string, string> =>
  JSON.parse(read(`locales/${lang}.json`)) as Record<string, string>;

/* ═════════════════════════ 几何 ═════════════════════════ */

test('IR2-F-03：奥秘浮窗与我方面板互避——面板挡在浮窗右侧时先缩宽再左移，右缘 ≤ 面板左缘 − 4', () => {
  const cases: [number, number, number][] = [
    [1920, 1080, 1.6],
    [1280, 800, 1.6],
    [1366, 768, 1.4],
    [1024, 768, 1],
  ];
  for (const [W, H, user] of cases) {
    const deckW = 280 * overlayEffectiveScale(user, H);
    // 面板停在屏顶（拖回顶部 / 旧版位置）：贴右缘、上缘 10%
    const deck = { x: Math.round(W - overlayEdgeGap(H) - deckW), y: Math.round(H * 0.1) };
    const opts = { innerW: W, innerH: H, fontScale: 1, userScale: user };
    const before = secretCandsPlacement({ ...opts, avoid: null });
    assert.ok(
      before.left + before.width > deck.x,
      `${W}x${H} s${user}：前置——缺省浮窗右缘 ${before.left + before.width} 应压住面板左缘 ${deck.x}`,
    );
    const p = secretCandsPlacement({ ...opts, avoid: deck });
    assert.ok(
      p.left + p.width <= deck.x - 4,
      `${W}x${H} s${user}：浮窗右缘 ${p.left + p.width} 越过面板左缘 ${deck.x} − 4`,
    );
    assert.ok(p.width >= Math.floor(13 * p.fontPx) - 1, `${W}x${H} s${user}：浮窗被压得太窄`);
    assert.ok(p.left >= 0);
  }
  // 面板整块在浮窗下方（16:10 默认让到结束回合下方，IR2-F-05）或被拖到浮窗左侧：照缺省
  const base = { innerW: 1280, innerH: 800, fontScale: 1, userScale: 1 };
  const plain = secretCandsPlacement({ ...base, avoid: null });
  assert.deepEqual(secretCandsPlacement({ ...base, avoid: { x: 1051, y: 437 } }), plain);
  assert.deepEqual(secretCandsPlacement({ ...base, avoid: { x: 5, y: 80 } }), plain);
  // 缺省与 overlay.css 同口径：左缘 50% + 24vh、宽 19em、字号 1.3vh
  const hd = secretCandsPlacement({
    innerW: 1920,
    innerH: 1080,
    fontScale: 1,
    userScale: 1,
    avoid: null,
  });
  assert.equal(hd.left, 1219);
  assert.equal(hd.width, 267);
});

test('IR2-F-04：留牌评分格压住面板时面板上缘让到评分格下方（16:10 / 4:3 / 1080p × 1.4）', () => {
  const cases: [number, number, number][] = [
    [1280, 800, 1],
    [1024, 768, 1],
    [1920, 1080, 1.4],
    [1366, 768, 1],
  ];
  for (const [W, H, user] of cases) {
    const stage = arenaDraftStagePos(null, arenaDraftStageRect(W, H), W, H);
    const rects = mulliganStatsRects({
      innerH: H,
      stageX: stage.x,
      stageY: stage.y,
      count: 4,
      scale: overlayStageScale(1, user),
    });
    assert.equal(rects.length, 4);
    const w = 280 * overlayEffectiveScale(user, H);
    for (const side of ['left', 'right'] as const) {
      const def = overlayDefaultPanelPos(side, w, W, H);
      const y = overlayPanelTopAvoiding({ x: def.x, y: def.y, w }, rects);
      for (const r of rects) {
        const xOverlap = Math.min(def.x + w, r.x + r.w) - Math.max(def.x, r.x);
        if (xOverlap > 0)
          assert.ok(
            y >= r.y + r.h,
            `${W}x${H} s${user} ${side}：面板上缘 ${y} 仍压评分格（格底 ${r.y + r.h}）`,
          );
      }
    }
  }
  // 前置（修前实测 hits x61）：1280×800 缺省对手面板横向压住最左一格 61px、上缘在格底之上
  const s800 = arenaDraftStagePos(null, arenaDraftStageRect(1280, 800), 1280, 800);
  const r800 = mulliganStatsRects({
    innerH: 800,
    stageX: s800.x,
    stageY: s800.y,
    count: 4,
    scale: 1,
  });
  const opp = overlayDefaultPanelPos('left', 224, 1280, 800);
  assert.equal(Math.min(opp.x + 224, r800[0]!.x + r800[0]!.w) - Math.max(opp.x, r800[0]!.x), 61);
  assert.ok(opp.y < r800[0]!.y + r800[0]!.h);
  // 3 张（先手）时选项区在中间 100vh：1280×800 两侧面板都不压
  const three = mulliganStatsRects({
    innerH: 800,
    stageX: s800.x,
    stageY: s800.y,
    count: 3,
    scale: 1,
  });
  assert.equal(overlayPanelTopAvoiding({ x: opp.x, y: opp.y, w: 224 }, three), opp.y);
  // 评分格宽随格内字号倍率放大（IR2-F-18），列宽封顶
  const k14 = mulliganStatsRects({ innerH: 1080, stageX: 0, stageY: 0, count: 4, scale: 1.4 });
  const k10 = mulliganStatsRects({ innerH: 1080, stageX: 0, stageY: 0, count: 4, scale: 1 });
  assert.ok(k14[0]!.w > k10[0]!.w && k14[0]!.h > k10[0]!.h);
  assert.ok(k14[0]!.w <= (128 * 10.8) / 4);
});

test('IR2-F-05：16:10 / 4:3 / 1366×768 上我方面板缺省落位让到结束回合下方；16:9 / 21:9 与对手面板不动', () => {
  for (const [W, H] of [
    [1280, 800],
    [1366, 768],
    [1024, 768],
    [1440, 900],
    [1920, 1200],
  ] as const) {
    const w = 280 * overlayEffectiveScale(1, H);
    const def = overlayDefaultPanelPos('right', w, W, H);
    const endTurn = overlayAvoidZones(W, H).find((z) => z.id === 'endTurn')!;
    const xOverlap = Math.min(def.x + w, endTurn.x + endTurn.w) - Math.max(def.x, endTurn.x);
    assert.ok(xOverlap > 0, `${W}x${H}：前置——贴边面板横向确实压着结束回合区`);
    assert.ok(
      def.y >= endTurn.y + endTurn.h,
      `${W}x${H}：我方面板上缘 ${def.y} 仍压结束回合区（区底 ${endTurn.y + endTurn.h}）`,
    );
    assert.ok(def.y <= H - 160, `${W}x${H}：让位后面板只剩 ${H - def.y}px`);
  }
  // 16:9（压 15%）与 21:9（不压）照旧 10%；对手面板不因为历史栏下移（有意保留，见函数注释）
  assert.deepEqual(overlayDefaultPanelPos('right', 280, 1920, 1080), { x: 1634, y: 108 });
  assert.equal(overlayDefaultPanelPos('right', 280, 2560, 1080).y, 108);
  assert.equal(overlayDefaultPanelPos('left', 224, 1280, 800).y, 80);
});

test('IR2-F-06：内容高只量可见子元素；固定高度面板只缩不放、缩到 0.7 也装不下就不缩', () => {
  // 末尾空墓地宿主 display:none（offsetTop / offsetHeight 都是 0）不再把自然高量成 ≈ 内距
  assert.equal(
    measureVisibleSpan(
      [
        { top: 8, height: 200, visible: true },
        { top: 0, height: 0, visible: false },
      ],
      8,
    ),
    208,
  );
  // CSS order 让 DOM 顺序与视觉顺序不一致：取极值，不看首尾
  assert.equal(
    measureVisibleSpan(
      [
        { top: 300, height: 30, visible: true },
        { top: 4, height: 40, visible: true },
      ],
      8,
    ),
    334,
  );
  assert.equal(measureVisibleSpan([{ top: 0, height: 0, visible: false }], 8), 0);
  assert.equal(bodyZoomFit(433, 200), 1, '装得下不放大（此前开局 / 等待态 2.2 倍）');
  assert.equal(bodyZoomFit(433, 500), 0.866);
  assert.equal(bodyZoomFit(525, 848), 1, '缩到 0.7 也装不下（0.62）：不缩，滚动');
  assert.equal(bodyZoomFit(0, 100), 1);
  assert.equal(bodyZoomRefit(1, 400, 500), 1, '上一轮没缩就不校正');
  assert.equal(bodyZoomRefit(0.8, 400, 420), 0.762);
  assert.equal(bodyZoomRefit(0.75, 400, 300), 1, '校正后仍只缩不放');
  assert.equal(bodyZoomRefit(0.72, 400, 500), 0.7);
});

test('IR2-F-18：舞台格内字号倍率 = 字号 × 悬浮层大小（坏值按 1）', () => {
  assert.equal(overlayStageScale(1, 1.4), 1.4);
  assert.equal(overlayStageScale(1.15, 1.2), 1.38);
  assert.equal(overlayStageScale(undefined, undefined), 1);
  assert.equal(overlayStageScale(0, Number.NaN), 1);
});

/* ═════════════════════════ 样式层叠 ═════════════════════════ */

/** 在 overlay.html 的 body 上补几块运行期才有的节点，按宿主样式表求层叠 */
const EXTRA = `
  <div id="r7-sandbox">
    <div class="panel"><div class="bg-combat-block"><div class="sep bg-combat-head head" id="combat-head"><span class="sep-label">x</span></div></div></div>
    <div class="panel"><div class="bg-hero-row"><span class="name">Ambassador Faelin</span><div class="bg-meta" id="bg-meta"><span class="bg-cloud-avg" id="bg-avg">Avg 3.21</span></div></div></div>
    <div class="panel"><div class="panel-body"><div class="sep"><span class="sep-label">x</span><span class="sample-tag" id="sample-tag">x</span></div>
      <div class="row secret-row" id="secret-row"><div class="gem">3</div><div class="name"><span>x</span></div><span class="secret-trigs" id="secret-trigs"></span></div>
      <div class="row unknown"><div class="gem r-unknown" id="gem-unknown">?</div></div>
      <div class="panel-turn"><span class="turn-elapsed"><svg class="ic" id="turn-ic"></svg></span></div>
    </div><div class="panel-footer" id="r7-footer"><span class="foot-pill think think-line" id="think"><span>x</span></span></div></div>
  </div>`;

/** withDom 给的文档（happy-dom 的 Document；测试工程不带 lib.dom） */
type Doc = DomContext['document'];

function cascade<T>(fn: (doc: Doc, env: CascadeEnv) => T): Promise<T> {
  const env: CascadeEnv = { rules: loadRules(hostSheets('overlay')), containerWidth: 1000 };
  return withDom(hostBodyHtml('overlay') + EXTRA, ({ document }) => fn(document, env));
}

const q = (doc: Doc, sel: string): Element => {
  const el = doc.querySelector(sel);
  assert.ok(el, `文档里没有 ${sel}`);
  return el as unknown as Element;
};

test('IR2-F-15：「上次战斗」标题行不再 space-between，标签紧跟折叠箭头（与「随从池」同对齐）', async () => {
  await cascade((doc, env) => {
    const head = q(doc, '#combat-head');
    assert.notEqual(usedValue(head, 'justify-content', env) ?? 'normal', 'space-between');
  });
});

test('IR2-F-16：独立竞技场窗胜率格至少 34px、不换行，低样本 ○ 与数字同行', async () => {
  await cascade((doc, env) => {
    const body = q(doc, '#arena-draft-body');
    (body as unknown as HTMLElement).innerHTML =
      '<div class="row"><span class="pct" id="arena-pct">51%</span></div>';
    const pct = q(doc, '#arena-pct');
    assert.equal(usedValue(pct, 'white-space', env), 'nowrap');
    assert.equal(usedValue(pct, 'width', env), 'auto');
    assert.equal(usedValue(pct, 'min-width', env), '34px');
  });
});

test('IR2-F-24：各面板副标题行的右内距 ≥ 工具条实际宽（卡组面板 5 枚 = 114px）', async () => {
  await cascade((doc, env) => {
    for (const id of ['deck-panel', 'opp-panel', 'bg-panel']) {
      const panel = q(doc, `#${id}`);
      const tools = panel.querySelectorAll('.panel-tools [data-tool]').length;
      assert.ok(tools >= 4, `#${id} 工具条枚数异常：${tools}`);
      const need = tools * 20 + (tools - 1) * 2 + 6;
      const row = panel.querySelector('.panel-sub-row');
      assert.ok(row, `#${id} 缺副标题行`);
      const pad = usedValue(row, 'padding-right', env) ?? '';
      const px = Number(/([\d.]+)px/.exec(pad)?.[1]);
      assert.ok(px >= need, `#${id}：副标题行右内距 ${pad} 小于工具条 ${tools} 枚所需 ${need}px`);
    }
  });
});

test('IR2-F-22：三枚舞台拖柄各带文字角标（两种语言都有、留牌与手牌标记可区分），静止态不再半透明', async () => {
  const zh = locale('zh-CN');
  const en = locale('en-US');
  await cascade((doc, env) => {
    const labelOf = (handle: string): string => {
      const label = q(doc, `${handle} .handle-label`);
      const key = label.getAttribute('data-i18n') ?? '';
      assert.ok(zh[key] && en[key], `${handle} 角标文案键 ${key} 缺语言`);
      return key;
    };
    const keys = ['#arena-draft-handle', '#mulligan-handle', '#opp-hand-markers-handle'].map(
      labelOf,
    );
    assert.equal(new Set(keys).size, 3, '三枚拖柄的角标不该同一句');
    assert.notEqual(zh[keys[1]!], zh[keys[2]!], '调度期并排的两枚拖柄中文角标相同');
    for (const handle of ['#arena-draft-handle', '#mulligan-handle', '#opp-hand-markers-handle'])
      assert.equal(usedValue(q(doc, handle), 'opacity', env), '1', `${handle} 静止态仍半透明`);
  });
});

test('IR2-F-10 / F-23：解锁态工具条 / 拉伸把手常显、回合计时图标用正文色；解锁态有开锁角标、锁定态有锁标', async () => {
  await cascade((doc, env) => {
    const html = doc.documentElement as unknown as HTMLElement;
    const tools = q(doc, '#deck-panel .panel-tools');
    assert.equal(usedValue(tools, 'opacity', env), '1', '工具条静止态仍压暗');
    const grip = q(doc, '#deck-panel .resize-grip');
    assert.equal(usedValue(grip, 'opacity', env), '1', '拉伸把手静止态仍压暗');
    assert.equal(winning(grip, 'color', env)?.value, 'var(--hm-text-2)');
    assert.equal(winning(q(doc, '#turn-ic'), 'color', env)?.value, 'var(--hm-text)');
    const unlock = q(doc, '#deck-panel .unlock-badge');
    const lock = q(doc, '#deck-panel .lock-badge');
    assert.equal(winning(unlock, 'color', env)?.value, 'var(--hm-warn-text)');
    assert.equal(winning(lock, 'color', env)?.value, 'var(--hm-text-2)');
    html.dataset.locked = 'false';
    assert.equal(usedValue(unlock, 'display', env), 'inline-flex', '解锁态没有开锁角标');
    assert.equal(usedValue(lock, 'display', env), 'none');
    // 三块面板标题行都有开锁角标，说明文案两种语言都在
    for (const id of ['deck-title', 'opp-title', 'bg-title']) {
      const row = q(doc, `#${id}`).parentElement;
      assert.ok(row?.querySelector('.unlock-badge[data-i18n-tip="overlay.unlockedTip"]'), id);
    }
  });
  // 锁定态另起一份文档来测（而不是复用上面那份改 data-locked）：happy-dom 的
  // Element.matches() 按 (元素, 选择器字符串) 缓存匹配结果，只在结构变动（appendChild /
  // removeChild）时清缓存，`html.dataset.locked = …` 这类纯属性改写不会使其失效
  // （happy-dom 20.14.5 `nodes/element/Element.ts` 的 `onSetAttribute` 只报告 MutationRecord，
  // 不调用 `Node.ts` 的 `[PropertySymbol.clearCache]`）。上面那份文档已经在 locked='false' 时对
  // `unlock`/`lock` 两个元素求过 `html[data-locked=…] …` 的匹配并缓存；若接着在同一文档里把
  // data-locked 改成 'true' 再问一次，两个元素都会读到解锁态缓存下的陈旧匹配结果——`.unlock-badge`
  // 命中 `html[data-locked='false']` 被缓存成「真」，锁定后 usedValue 仍报 'inline-flex'（本条目
  // 复现的正是这个假红：CSS 本身在 overlay.css:2494-2503 是对的，`.unlock-badge` 默认
  // `display:none`，只有 `html[data-locked='false']` 才覆写为 `inline-flex`，没有任何规则让锁定态
  // 命中）。全新文档没有这份陈旧缓存，能拿到真实计算结果。
  await cascade((doc, env) => {
    const html = doc.documentElement as unknown as HTMLElement;
    html.dataset.locked = 'true';
    const unlock = q(doc, '#deck-panel .unlock-badge');
    const lock = q(doc, '#deck-panel .lock-badge');
    assert.equal(usedValue(unlock, 'display', env), 'none', '锁定态不该挂开锁角标');
    assert.equal(usedValue(lock, 'display', env), 'inline-flex');
  });
  const zh = locale('zh-CN');
  const en = locale('en-US');
  assert.ok(zh['overlay.unlockedTip'] && en['overlay.unlockedTip']);
});

test('NEW-overlay（HUD 图标对比度）：低透明度光晕（data-halo=on）下，无专属信号色的手牌/牌库/奥秘图标补描边；常态与有专属色的生命图标都不吃这条规则', async () => {
  await cascade((doc, env) => {
    const html = doc.documentElement as unknown as HTMLElement;
    const sandbox = q(doc, '#r7-sandbox');
    sandbox.insertAdjacentHTML(
      'beforeend',
      '<div class="hud-pill deck"><svg class="ic" id="deck-ic-probe"></svg></div>' +
        '<div class="hud-pill hand"><svg class="ic" id="hand-ic-probe"></svg></div>' +
        '<div class="hud-pill secret"><svg class="ic" id="secret-ic-probe"></svg></div>' +
        '<div class="hud-pill hp"><svg class="ic" id="hp-ic-probe"></svg></div>',
    );
    const deckIc = q(doc, '#deck-ic-probe');
    const handIc = q(doc, '#hand-ic-probe');
    const secretIc = q(doc, '#secret-ic-probe');
    const hpIc = q(doc, '#hp-ic-probe');
    const three: [string, Element][] = [
      ['deck', deckIc],
      ['hand', handIc],
      ['secret', secretIc],
    ];
    // 默认态不挂这圈描边是有意的：图标的非文本对比度由胶囊自己的 --hm-chip-bg 兜（最坏 ≥8.4:1），
    // 不靠描边——下面「R9-X1」两条用例锁胶囊底与图标色。这里只锁光晕描边不外溢到默认态（观感稳定）。
    for (const [label, el] of [...three, ['hp', hpIc] as [string, Element]])
      assert.equal(
        usedValue(el, 'filter', env) ?? 'none',
        'none',
        `${label}：默认态不该挂光晕描边（对比度靠胶囊底，见 R9-X1 用例）`,
      );
    // 同一份文档里翻转祖先属性再复查（也是 NEW-overlay-03 缓存修复的一次真实场景验证）
    html.dataset.halo = 'on';
    for (const [label, el] of three) {
      const filtered = usedValue(el, 'filter', env) ?? '';
      assert.ok(filtered.includes('drop-shadow'), `${label}：低透明度下应补描边，实际 ${filtered}`);
    }
    // 生命胶囊已经用 --hm-err-text 这种专属信号色，选择器没有它，不该多一层描边
    assert.equal(usedValue(hpIc, 'filter', env) ?? 'none', 'none', 'hp 不该吃这条兜底规则');
    html.dataset.halo = 'off';
    for (const [label, el] of three)
      assert.equal(
        usedValue(el, 'filter', env) ?? 'none',
        'none',
        `${label}：光晕关掉后描边应跟着撤掉`,
      );
  });
});

/** 皮肤注入表里的面板面 RGB（'15 16 22'）→ 颜色 */
function surfaceOf(vars: Record<string, string>): { r: number; g: number; b: number; a: number } {
  const [r, g, b] = (vars['--hm-surface-rgb'] ?? '').split(' ').map(Number);
  assert.ok(Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b), '取不到面板面色');
  return { r: r!, g: g!, b: b!, a: 1 };
}

test('IR2-F-10 / F-23：静止态图标（二级字）与开锁角标（warn 字）压面板面 ≥3:1，深浅两套皮肤', () => {
  const skins: [string, Partial<SkinSettings>][] = [
    ['石板 · 深色', {}],
    ['象牙 · 浅色', { skinPreset: 'ivory', skinBase: 'light', skinBgColor: '#f2f2f5' }],
  ];
  for (const [label, patch] of skins) {
    const vars = skinToCssVars(deriveSimple({ ...SKIN_SETTING_DEFAULTS, ...patch }), 'overlay', {});
    const bg = surfaceOf(vars);
    for (const key of ['--hm-text-2', '--hm-warn-text', '--hm-text']) {
      const fg = parseColor(vars[key]);
      assert.ok(fg, `${label} 取不到 ${key}：${vars[key]}`);
      const ratio = contrast(fg, bg);
      assert.ok(ratio >= 3, `${label} ${key} 压面板面只有 ${ratio.toFixed(2)}:1`);
    }
  }
});

/*
 * R9-X1（r10）：默认态（出厂不透明度 .94，不挂 data-halo）对手 HUD 手牌 / 牌库 / 奥秘图标的非文本对比度。
 * 图标（.ic 描边 currentColor，颜色继承 .panel 的 --hm-text）紧邻的颜色是胶囊自己的底 --hm-chip-bg
 * （面板面 × .8），WCAG 1.4.11 比的就是这一对。下面第一条在宿主真实的 #opp-hp 里锁「默认态就有这层底、
 * 不随光晕切换、图标不另上色」，第二条按令牌把这一对的最坏对比度算出来。
 * 扫描在留牌场景报的 2.73 / 2.85 不是这一对：那枚胶囊折到第二行被 #opp-hp 的单行高度裁掉（D2-04），
 * 扫描照它的盒子取到的是同位置工具条「区块」按钮的图标像素（--hm-text-2）。
 */
test('R9-X1：默认态（不挂 data-halo）对手 HUD 手牌 / 牌库 / 奥秘胶囊恒有 --hm-chip-bg 底色（面板面 .8，不随光晕切换），图标描边 currentColor、颜色继承正文色', async () => {
  await cascade((doc, env) => {
    const html = doc.documentElement as unknown as HTMLElement;
    html.removeAttribute('data-halo');
    const kinds = ['deck', 'hand', 'secret'];
    // 结构照 overlayHud.fillHud：span.hud-pill.<cls> > svg.ic + span（数字）
    (q(doc, '#opp-hp') as unknown as HTMLElement).innerHTML = kinds
      .map(
        (cls) =>
          `<span class="hud-pill ${cls}" id="x1-${cls}"><svg class="ic" id="x1-${cls}-ic"></svg><span>3</span></span>`,
      )
      .join('');
    const text = resolveVars(q(doc, '#opp-hp'), 'var(--hm-text)', env);
    assert.ok(parseColor(text), `#opp-hp 处的 --hm-text 解析不出颜色：${text}`);
    const backgrounds: string[] = [];
    for (const cls of kinds) {
      const pill = q(doc, `#x1-${cls}`);
      const ic = q(doc, `#x1-${cls}-ic`);
      assert.equal(
        winning(pill, 'background', env)?.value,
        'var(--hm-chip-bg)',
        `${cls}：默认态胶囊底不是 --hm-chip-bg`,
      );
      assert.equal(
        winning(pill, 'background-color', env)?.value,
        undefined,
        `${cls}：有别的规则单独改了胶囊底色`,
      );
      const bg = usedValue(pill, 'background', env) ?? '';
      assert.match(bg, /^rgba\(\d+ \d+ \d+ \/ 0\.8\)$/, `${cls}：胶囊底没解析成面板面 × .8：${bg}`);
      backgrounds.push(bg);
      assert.equal(usedValue(ic, 'stroke', env), 'currentColor', `${cls}：图标描边不跟 color 走`);
      assert.equal(
        inheritedValue(ic, 'color', env),
        text,
        `${cls}：图标颜色不是正文色（另上色要重算对比度）`,
      );
    }
    // 光晕态只加图标描边（上面 NEW-overlay 那条），胶囊底不跟着变
    html.dataset.halo = 'on';
    kinds.forEach((cls, i) =>
      assert.equal(
        usedValue(q(doc, `#x1-${cls}`), 'background', env),
        backgrounds[i],
        `${cls}：胶囊底随光晕变了`,
      ),
    );
  });
});

test('R9-X1：HUD 胶囊里继承正文色的单色图标压胶囊底 ≥3:1（WCAG 1.4.11），胶囊底垫纯白 / 纯黑取最坏、不计面板玻璃，任何面板不透明度都成立；全部预设 × 深 / 浅 / 跟随系统', () => {
  // 胶囊底 = 面板面 × chipAlpha 叠在「面板玻璃叠游戏画面」上。玻璃叠画面的结果落在纯黑与纯白之间，
  // 直接拿两端垫底就是任何 --panel-alpha、任何游戏画面下的最坏情况（比出厂 .94 实际值严得多）。
  // chipAlpha：tokens.css 的 .panel 段写死一份，皮肤注入表按 overlay.chipAlpha 另写一份，
  // 谁在面板里生效都按较小（更透 = 更差）的那个算。
  const literal = /--hm-chip-bg: rgba\(var\(--hm-surface-rgb\) \/ ([\d.]+)\)/.exec(
    read('src/renderer/styles/tokens.css'),
  );
  assert.ok(literal, 'tokens.css 里找不到 --hm-chip-bg 的面板面公式');
  const tokenAlpha = Number(literal[1]);
  assert.ok(tokenAlpha > 0 && tokenAlpha <= 1, `--hm-chip-bg 不透明度异常：${literal[1]}`);
  const white = { r: 255, g: 255, b: 255, a: 1 };
  const black = { r: 0, g: 0, b: 0, a: 1 };
  // 跟随系统 = skinBase 'auto' + 系统深 / 浅（deriveSimple 第二参）
  const bases: [string, Partial<SkinSettings>, boolean][] = [
    ['深色', { skinBase: 'dark' }, false],
    ['浅色', { skinBase: 'light' }, false],
    ['跟随系统 · 系统浅色', { skinBase: 'auto' }, true],
    ['跟随系统 · 系统深色', { skinBase: 'auto' }, false],
  ];
  const low: string[] = [];
  for (const preset of PRESET_IDS) {
    for (const [baseLabel, patch, prefersLight] of bases) {
      const label = `${preset} · ${baseLabel}`;
      const vars = skinToCssVars(
        deriveSimple({ ...SKIN_SETTING_DEFAULTS, skinPreset: preset, ...patch }, prefersLight),
        'overlay',
        {},
      );
      const surface = surfaceOf(vars);
      const injected = /\/ ([\d.]+)\)$/.exec(vars['--hm-chip-bg'] ?? '');
      const chipAlpha = Math.min(tokenAlpha, injected ? Number(injected[1]) : tokenAlpha);
      const fg = parseColor(vars['--hm-text']);
      assert.ok(fg, `${label} 取不到 --hm-text：${vars['--hm-text']}`);
      for (const [underLabel, under] of [
        ['纯白', white],
        ['纯黑', black],
      ] as const) {
        const ratio = contrast(fg, over({ ...surface, a: chipAlpha }, under));
        if (ratio < 3) low.push(`${label} 垫${underLabel}：${ratio.toFixed(2)}:1`);
      }
    }
  }
  assert.deepEqual(low, [], 'HUD 图标压胶囊底不足 3:1');
});

test('IR2-F-11：次级小字补 9px 兜底公式并提到二级字；舞台格头行二级字；思考计时是普通胶囊', async () => {
  await cascade((doc, env) => {
    const tag = q(doc, '#sample-tag');
    const size = winning(tag, 'font-size', env)?.value ?? '';
    assert.match(size, /calc\(9px \/ var\(--overlay-scale/, `sample-tag 字号没接兜底公式：${size}`);
    assert.equal(winning(tag, 'color', env)?.value, 'var(--hm-text-2)');
    const opts = q(doc, '#mulligan-options') as unknown as HTMLElement;
    opts.innerHTML = '<div class="mulligan-card-head" id="mull-head">x</div>';
    assert.equal(winning(q(doc, '#mull-head'), 'color', env)?.value, 'var(--hm-text-2)');
    const think = q(doc, '#think');
    assert.equal(usedValue(think, 'width', env), undefined, '思考胶囊仍独占一行');
    assert.equal(winning(think, 'color', env)?.value, 'var(--hm-text-2)');
  });
});

test('IR2-F-12：悬浮层未知牌的「?」宝石用正文色（宝石渐变白字由 r7-uicss IR2-E-10 同源修复）', async () => {
  // 普通 / 稀有 / 史诗 / 传说四档宝石的白字对比度是两窗共用的 --hm-gem-* 渐变问题，r7-uicss（IR2-E-10）
  // 已按「上段白字 ≥4.5」压暗渐变；悬浮层这边只剩自己选择器上的一处：未知牌行的「?」压深灰渐变用了二级字
  await cascade((doc, env) => {
    assert.equal(winning(q(doc, '#gem-unknown'), 'color', env)?.value, 'var(--hm-text)');
  });
  const vars = skinToCssVars(deriveSimple({ ...SKIN_SETTING_DEFAULTS }), 'overlay', {});
  const fg = parseColor(vars['--hm-text']);
  assert.ok(fg, '取不到 --hm-text');
  const tokens = read('src/renderer/styles/tokens.css');
  const stops = [
    .../--hm-gem-unknown: linear-gradient\(180deg, (#[0-9a-f]{6}), (#[0-9a-f]{6})\)/i
      .exec(tokens)!
      .slice(1),
  ];
  for (const stop of stops) {
    const ratio = contrast(fg, parseColor(stop)!);
    assert.ok(ratio >= 4.5, `「?」压 ${stop} 只有 ${ratio.toFixed(2)}:1`);
  }
});

test('IR2-F-20：底栏单行不折（胶囊收缩省略）；奥秘行卡名留 6 字、触发标签先收；战棋英雄名留 7.5em、场均先省略', async () => {
  await cascade((doc, env) => {
    const foot = q(doc, '#r7-footer');
    assert.equal(usedValue(foot, 'flex-wrap', env), 'nowrap');
    assert.equal(usedValue(foot, 'overflow-y', env), 'hidden');
    assert.equal(usedValue(q(doc, '#think'), 'min-width', env), '0');
    const trigs = q(doc, '#secret-trigs');
    assert.equal(usedValue(trigs, 'flex', env), '0 1 auto');
    assert.equal(usedValue(trigs, 'min-width', env), '0');
    const name = q(doc, '#secret-row .name');
    assert.equal(usedValue(name, 'min-width', env), 'min(6em, 45%)');
    assert.equal(usedValue(q(doc, '#bg-meta'), 'flex-shrink', env), '1');
    assert.equal(usedValue(q(doc, '#bg-avg'), 'text-overflow', env), 'ellipsis');
    assert.equal(usedValue(q(doc, '.bg-hero-row .name'), 'min-width', env), 'min(7.5em, 50%)');
  });
});

/* ═════════════════════════ 文案 ═════════════════════════ */

test('IR2-F-21：战棋今日一行英文数量不再贴在「Top 4」后（「Top 4 2」读成「前 42」）', () => {
  const en = locale('en-US');
  for (const key of ['session.bgTop1', 'session.bgTop4', 'session.duoTop1', 'session.duoTop2']) {
    const v = en[key] ?? '';
    assert.match(v, /×\{n\}/, `${key} 数量前缺 ×：${v}`);
  }
  assert.doesNotMatch(en['session.bgTop4'] ?? '', /Top 4 \{n\}/);
});

test('IR2-F-17 / F-13 文案：入组样本少与收起两种语言都在', () => {
  const zh = locale('zh-CN');
  const en = locale('en-US');
  for (const key of [
    'arena.lowDeckSample',
    'arena.offerLowDeckSampleTip',
    'overlay.countersCollapse',
  ])
    assert.ok(zh[key] && en[key], `缺文案 ${key}`);
  // 「入组样本少」与胜率格的「样本 N」不是一个口径：说明里两个都点名
  assert.ok((zh['arena.offerLowDeckSampleTip'] ?? '').includes('样本'));
});
