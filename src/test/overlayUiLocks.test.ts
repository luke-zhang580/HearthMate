/**
 * 悬浮层视觉修复的样式锁（WP-1J，D2 截图审阅）。
 *
 * 渲染层 CSS 进不了 happy-dom 的布局，这里做两类断言：
 *   · 源码锁：那条声明确实按修复后的形态存在（每条扫描先断言扫描面非空，零匹配不许静默全绿）；
 *   · 按真实令牌算对比度：取 skinToCssVars 的产出，按底色合成后算 WCAG 比值。
 * 布局类的真实效果（胶囊折行、部落两行、图例不裁字）另有 D2 截图工具前后对比，见交付报告。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  contrast,
  deriveSimple,
  over,
  parseColor,
  skinToCssVars,
  SKIN_SETTING_DEFAULTS,
} from '../shared/skin.js';
import type { SkinSettings } from '../shared/skin.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};
const OVERLAY = 'src/renderer/styles/overlay.css';
const COMP = 'src/renderer/styles/components-overlay.css';
const TOKENS = 'src/renderer/styles/tokens.css';

/** 取一条规则的声明体；找不到直接失败 */
function ruleBody(css: string, selector: string): string {
  const start = css.indexOf(selector);
  assert.ok(start >= 0, `找不到规则 ${selector}`);
  const open = css.indexOf('{', start);
  const close = css.indexOf('}', open);
  assert.ok(open > 0 && close > open, `${selector} 规则体不完整`);
  return css.slice(open + 1, close);
}

function vars(patch: Partial<SkinSettings>): Record<string, string> {
  return skinToCssVars(deriveSimple({ ...SKIN_SETTING_DEFAULTS, ...patch }), 'overlay', {});
}

function rgbTriple(v: string): { r: number; g: number; b: number; a: number } {
  const [r, g, b] = v.split(' ').map(Number);
  return { r: r!, g: g!, b: b!, a: 1 };
}

test('D2-06：战棋英雄名走 --hm-text，浅色皮肤下压在 .98 shade 上仍读得出', () => {
  const css = read(OVERLAY);
  const name = ruleBody(css, '.bg-hero-row .name {');
  assert.match(name, /color: var\(--hm-text\);/, '.bg-hero-row .name 应取 --hm-text');
  assert.doesNotMatch(name, /--hm-text-on-tile/, '白字压浅色 shade：「象牙」下 1.22:1');
  // 名牌区就是 shade 最不透明的那一段（.98）：按两种皮肤、黑 / 白两种卡图像素垫底核算
  assert.match(ruleBody(css, '.bg-hero-row .shade {'), /rgba\(var\(--hm-shade-rgb\) \/ 0\.98\)/);
  const rows: string[] = [];
  for (const patch of [
    { skinPreset: 'ivory', skinBase: 'light' as const, skinBgColor: '#f2f2f5' },
    { skinPreset: 'slate', skinBase: 'dark' as const },
  ]) {
    const v = vars(patch);
    const shade = { ...rgbTriple(v['--hm-shade-rgb']!), a: 0.98 };
    for (const art of [0, 255]) {
      const bg = over(shade, { r: art, g: art, b: art, a: 1 });
      const ratio = contrast(parseColor(v['--hm-text'])!, bg);
      if (ratio < 4.5) rows.push(`${patch.skinPreset} 卡图 ${art}：${ratio.toFixed(2)}:1`);
      if (patch.skinPreset === 'ivory') {
        // 反证：旧写法（--hm-text-on-tile 白字）在这里确实看不见
        assert.ok(contrast(parseColor(v['--hm-text-on-tile'])!, bg) < 1.5);
      }
    }
  }
  assert.deepEqual(rows, [], '英雄名对比度不足');
});

test('浅色底片名单与 .bg-hero-row 互不冲突：名字不再是白字，名单里也不该有它', () => {
  const tokens = read(TOKENS);
  assert.ok(tokens.includes("html[data-base='light'] .row .name > span"), '浅色底片名单不见了');
  assert.ok(!tokens.includes("html[data-base='light'] .bg-hero-row"), '.bg-hero-row 不再需要底片');
  // 下个对手行原来单独改成 --hm-text 才可读，现在与普通行同色，特例规则只留字重
  const css = read(OVERLAY);
  const next = ruleBody(css, '.bg-hero-row.next-opp .name {');
  assert.match(next, /font-weight: 600/);
});

test('D2-04：HUD 胶囊组可收缩、单行高度内折行整枚隐藏；标题有下限 / 整词不缩', () => {
  const css = read(COMP);
  const hud = ruleBody(css, '.hud-pills,\n#deck-hp,\n#opp-hp {');
  assert.match(hud, /flex: 0 1 auto;/, '胶囊组不收缩：标题会被挤到宽 0');
  assert.match(hud, /min-width: 0;/);
  assert.match(hud, /flex-wrap: wrap;/, '放不下的胶囊要整枚折走，而不是越出面板');
  assert.match(hud, /height: 18px;/);
  assert.match(hud, /overflow: hidden;/);
  assert.doesNotMatch(hud, /flex: none/);
  assert.match(ruleBody(css, '#deck-title {'), /min-width: 4em;/);
  // `#opp-title {` 也是通用标题规则选择器列表的结尾：取单独那条（以右括号开头的下一条规则）
  assert.match(ruleBody(css, '}\n#opp-title {'), /flex: none;/);
  // overlay.css 的 .panel-hp 同口径（此前被 id 选择器的 flex: none 压住）
  assert.match(ruleBody(read(OVERLAY), '.panel-hp {'), /flex: 0 1 auto;/);
});

test('D2-08：战棋「可用部落 / 饰品 / 差一张三连」行可以换到第二行，不被 .bg-chip 的定高裁掉', () => {
  const chip = ruleBody(read(COMP), '.bg-chip {');
  // 前提：.bg-chip 本身是定高 + 裁切（这三行同时挂着它）
  assert.match(chip, /height: 20px;/);
  assert.match(chip, /overflow: hidden;/);
  const css = read(OVERLAY);
  const rows = ruleBody(css, '.bg-env-trinkets,\n.bg-env-races,\n.bg-env-triples {');
  assert.match(rows, /flex-wrap: wrap;/);
  assert.match(rows, /height: auto;/, '可换行却被钉成一行高：第 5 个部落看不见');
  assert.match(rows, /min-height: 20px;/);
  // overlay.css 在 components-overlay.css 之后加载，同特异性后者生效
  const html = read('src/renderer/overlay.html');
  assert.ok(
    html.indexOf('styles/components-overlay.css') < html.indexOf('styles/overlay.css'),
    '加载顺序变了：overlay.css 的放开高度会被 .bg-chip 的定高压回去',
  );
  // TS 侧三行确实同时挂着 .bg-chip（否则这条锁锁的是空气）
  const ts = read('src/renderer/src/overlayBg/main.ts');
  assert.match(ts, /'bg-chip bg-env-races/);
});

test('IR-F-10：战棋环境区单列排布；金币 / MMR 纯文本行可折行，不被 .bg-chip 的 nowrap 硬裁', () => {
  const css = read(OVERLAY);
  const env = ruleBody(css, '.bg-env {');
  // 旧写法「固定两行、按列增长」：部落 / 金币 / 商店 / 三连 / 饰品 / MMR 常同时 4–6 项 → 三列 × 83px
  assert.doesNotMatch(env, /grid-auto-flow: column/, '环境区仍按列增长：≥3 项挤成窄列');
  assert.doesNotMatch(env, /grid-template-rows/);
  assert.match(env, /display: flex;/);
  assert.match(env, /flex-direction: column;/);
  // 纯文本行（金币 / MMR）：.bg-chip 是定高 20px + nowrap + overflow:hidden，文本超宽被硬裁、无省略号
  const text = ruleBody(css, '.bg-env-text {');
  assert.match(text, /white-space: normal;/);
  assert.match(text, /height: auto;/);
  assert.match(text, /overflow-wrap: anywhere;/);
  const ts = read('src/renderer/src/overlayBg/main.ts');
  // 金币行 D2-30 #4 起移到头部胶囊（环境区不再有它）；MMR 行仍是整串文本，须挂 .bg-env-text
  assert.doesNotMatch(ts, /bg-gold-row/, '环境区仍在造金币行');
  assert.match(ts, /'bg-chip bg-env-races bg-env-text'/, '对手 MMR 行没挂 .bg-env-text');
});

test('UI-07：悬浮层面板不再用 backdrop-filter；低不透明度时的文字光晕走 --hm-text-halo（深浅两套）', () => {
  // 透明置顶窗里 backdrop-filter 采样不到游戏画面（WebView2 只看得到自己窗口的透明底），白占 GPU
  const comp = read(COMP);
  const panel = ruleBody(comp, '\n.panel {');
  assert.doesNotMatch(panel, /backdrop-filter/, '.panel 仍挂着 backdrop-filter');
  for (const css of [comp, read(OVERLAY)]) {
    assert.doesNotMatch(
      css.replace(/\/\*[\s\S]*?\*\//g, ''),
      /backdrop-filter:\s*blur/,
      '悬浮层样式里还有 blur 背景滤镜',
    );
  }
  // 光晕 token：深色（暗晕）与浅色（亮晕）各一份，浅色块必须覆盖
  const tokens = read(TOKENS);
  assert.match(ruleBody(tokens, ':root {'), /--hm-text-halo:/, 'A 段缺 --hm-text-halo');
  assert.match(
    ruleBody(tokens, "html[data-base='light'] {"),
    /--hm-text-halo:[^;]*255, 255, 255/,
    '浅色块没把光晕换成亮色（深字配暗晕更糊）',
  );
  // 窗壳 data-halo=on 时面板文字吃光晕；主播遮罩不透明，不吃
  const halo = ruleBody(read(OVERLAY), "html[data-halo='on'] .panel:not(.streamer-mask) {");
  assert.match(halo, /text-shadow: var\(--hm-text-halo\);/);
});

test('UX-3 + IR2-G-04：卡组 / 对手 / 战棋面板标题行都有锁定角标（i-lock + 说明 tip），只在锁定态显示，且是可点的解锁键', () => {
  const html = read('src/renderer/overlay.html');
  for (const id of ['deck-title', 'opp-title', 'bg-title']) {
    const at = html.indexOf(`id="${id}"`);
    assert.ok(at > 0, `找不到 #${id}`);
    const row = html.slice(at, html.indexOf('</div>', at));
    assert.match(row, /class="lock-badge"/, `#${id} 所在标题行没有锁定角标`);
    // IR2-G-04：角标是 <button>（此前 aria-hidden 的 span，锁定后悬浮层里没有任何解锁点）
    assert.match(row, /<button\s+type="button"\s+class="lock-badge"/, `#${id} 的锁定角标不是按钮`);
    assert.doesNotMatch(row, /class="lock-badge"[^>]*aria-hidden/, '解锁键不能对读屏隐藏');
    assert.match(row, /data-i18n-tip="overlay\.lockBadge\.tip"/);
    assert.match(row, /data-i18n-aria="overlay\.lockBadge\.aria"/);
    assert.match(row, /href="#i-lock"/);
  }
  const css = read(OVERLAY);
  assert.match(ruleBody(css, '\n.lock-badge {'), /display: none;/, '解锁态不该常挂锁标');
  assert.match(ruleBody(css, "html[data-locked='true'] .lock-badge {"), /display: inline-flex;/);
  // 按住 Alt（data-peek）时接指针并亮起
  assert.match(ruleBody(css, "html[data-peek='true'] .lock-badge {"), /pointer-events: auto;/);
});

/** 取 `@media (forced-colors: active) { … }` 整段（按花括号配对）；找不到直接失败 */
function forcedColorsBlock(css: string, rel: string): string {
  const head = '@media (forced-colors: active) {';
  const start = css.indexOf(head);
  assert.ok(start >= 0, `${rel} 没有 forced-colors 段`);
  let depth = 0;
  for (let i = start + head.length - 1; i < css.length; i += 1) {
    if (css[i] === '{') depth += 1;
    else if (css[i] === '}') {
      depth -= 1;
      if (depth === 0) return css.slice(start + head.length, i);
    }
  }
  throw new Error(`${rel} 的 forced-colors 段花括号不配对`);
}

test('UI-18：强制配色（Windows 高对比度）下靠内阴影 / 彩底表达的状态改用 outline / border + 系统色', () => {
  const overlay = forcedColorsBlock(read(OVERLAY), OVERLAY);
  // 3A 移交清单点名的几类：焦点环、协同高亮三档、关联 / 已知左缘线、推荐格、留牌徽章
  for (const sel of [
    'button:focus-visible',
    '[data-card-id].synergy {',
    '[data-card-id].synergy-src {',
    '[data-card-id].synergy-locked {',
    '.row.linked::before',
    '.arena-draft-card-widget.arena-offer-best .arena-draft-card-stats',
    '.mulligan-card-widget.mull-offer-best .mulligan-card-stats',
    '.mulligan-card-badge {',
    '.ohm-chips .ohm-chip.known {',
  ]) {
    assert.ok(overlay.includes(sel), `forced-colors 段漏了 ${sel}`);
  }
  // 强制配色下 box-shadow 被丢弃：这一段里写 box-shadow 等于没写
  assert.doesNotMatch(overlay, /box-shadow/, 'forced-colors 段不能再靠 box-shadow');
  assert.match(overlay, /Highlight/);
  assert.match(overlay, /CanvasText/);
  // 伪元素色条的背景会被系统换掉：必须钉住
  assert.match(overlay, /forced-color-adjust: none;/);
  // 两个窗口共用的卡牌行 / 焦点环在 tokens.css
  const shared = forcedColorsBlock(read(TOKENS), TOKENS);
  assert.match(shared, /:focus-visible \{\s*outline: 2px solid Highlight;/);
  assert.ok(shared.includes('.hm-cardrow.linked'), 'tokens.css forced-colors 段漏了主窗关联行');
  assert.ok(shared.includes('.row.arena-offer-best'), 'tokens.css forced-colors 段漏了推荐行');
  assert.doesNotMatch(shared, /box-shadow/);
});

test('D2-23：悬浮层文字弹层只给宿主定宽，内层随宿主（不再比内容区宽出一个 padding）', () => {
  const tokens = read(TOKENS);
  // 宿主：border-box 定宽 + 内边距 + overflow:hidden（overlay.css）——内层再定同宽必然溢出
  assert.match(ruleBody(tokens, '#card-pop.text-mode,\n.pop-text {'), /width: 220px;/);
  assert.match(ruleBody(tokens, '#card-pop {'), /padding: 8px;/);
  // 行首锚定：overlay.css 前面还有 `body.solo-panel #card-pop {`（IR-F-02 的 no-drag），子串会先命中它
  assert.match(ruleBody(read(OVERLAY), '\n#card-pop {'), /overflow: hidden;/);
  const inner = ruleBody(tokens, '#card-pop.text-mode .pop-text {');
  assert.match(inner, /width: auto;/, '内层仍定宽 220：英文图例末尾字母被裁');
  assert.match(inner, /overflow-wrap: break-word;/);
});

test('D1-13：低样本不降透明 / 不整块变灰，CSS 里不再有写死中文的 content', () => {
  const files = [OVERLAY, COMP, 'src/renderer/styles/main.css', TOKENS];
  for (const rel of files) {
    const css = read(rel).replace(/\/\*[\s\S]*?\*\//g, '');
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const selectors = m[1]!.trim();
      if (!/low-data/.test(selectors)) continue;
      assert.doesNotMatch(
        m[2]!,
        /opacity|filter:\s*grayscale/,
        `${rel} 的 ${selectors} 还在靠透明度 / 变灰表达「样本少」（§4.2 数值不变灰、不降透明）`,
      );
    }
    // CSS content 里的中文不走 i18n，英文界面照样显示中文（旧的 `○ 样本少` 死规则）
    assert.doesNotMatch(css, /content:\s*'[^']*[一-鿿][^']*'/, `${rel} 的 content 写死了中文`);
  }
  // 低样本类名本身仍由 TS 挂着（语义不丢，只是不再有降透明的表现规则）
  assert.match(read('src/renderer/src/overlayConstructed/arena.ts'), /'arena-offer-low-data'/);
  const overlay = read(OVERLAY);
  assert.match(ruleBody(overlay, '.arena-draft-options {'), /align-content: start;/);
  const note = ruleBody(overlay, '.arena-draft-options > .arena-draft-note {');
  assert.match(note, /grid-column: 1 \/ -1;/);
  assert.match(note, /background: var\(--hm-stage-bg\);/, '注记落在游戏画面上，要垫舞台深底');
  assert.match(ruleBody(read(COMP), '.arena-draft-note {'), /color: var\(--hm-text-3\);/);
  // 头行 / sample 态徽章的样式在
  assert.match(
    ruleBody(overlay, '.arena-draft-card-head .low {'),
    /color: var\(--hm-sample-text\);/,
  );
  assert.match(
    ruleBody(overlay, '.mulligan-card-badge.mull-adv-sample {'),
    /color: var\(--hm-sample-text\);/,
  );
  // TS 侧：头行、○、注记都真的有产出点（不是只留 CSS）
  const arena = read('src/renderer/src/overlayConstructed/arena.ts');
  assert.match(arena, /arena-draft-card-head/);
  assert.match(arena, /arena-draft-note/);
  assert.match(arena, /shape\('sample', 'pre'\)/);
  assert.match(read('src/renderer/src/overlayConstructed/mulligan.ts'), /mulligan-card-head/);
});
