/**
 * 布局回归锁（源码锁；渲染层进不了 .test-dist，Electron 在 CI 里起不来）。
 *
 * 真机反馈过四处「糊成一团 / 看不见」，全部来自同两种毛病：
 *   ① **定高容器遇上可变内容** —— 盒子写死 height，内容一超过就整段溢出压在别人身上；
 *   ② **复用了别处的类名，被那边的声明压过，而压过之后没人把差异还回来**。
 *
 * ── 其一：行高（`class="setting-row row"` 里的 `.row`）
 * tokens.css 的 `.row` 是悬浮层的**定高**卡牌行，写了
 * `height: calc(var(--row-h) * var(--body-zoom))`（27px）与 `min-height: 0`；
 * 它和 `.setting-row` 同特异性、在 tokens.css 里更靠后，于是每条设置行都被钉成 27px。
 * 内容一超过就整段溢出压在下一行上——换行的标签溢 4px、带 hint 的行溢 37px、
 * `.col` 行（炉石目录 / OBS 地址 / Twitch 令牌等 8 条）溢 47–87px。
 *
 * ── 其二：粘顶（`.is-sticky`）
 * 设置页左栏分组导航钉在 72px 不动，正文整段从它底下滑过去。
 * 根因不是某一条规则写错了，而是**取消粘顶的规则够不着它**：
 *
 *   main.css  @container (max-width: 1099px) { .tab > .is-sticky { position: static } }
 *
 * 这条只对「`.tab` 的直接子元素」且「挂了 `.is-sticky` 类」的节点生效。两个反例各犯一半：
 *   · `.settings-nav` 是 `.tab` 的直接子元素，却把 position/top/align-self 自己抄了一份、
 *     没挂类名 → 窄屏塌成单列后仍然粘顶，压住整张设置卡；
 *   · `#skin-preview` 挂了类名，却埋在折叠组的块流里、不是 `.tab` 的直接子元素 → 取消规则
 *     扫不到，而且没有任何人给它预留槽位，240×140 的框直接盖住「基底 / 背景 / 遮罩强度」等行。
 *
 * 所以这里锁两件事：粘顶三件套只有 `.is-sticky` 一个出处；挂了它的节点必须是 `.tab` 的直接子元素。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { hostBodyHtml, withDom } from './fixtures/dom';
import {
  describe as describeEl,
  hostSheets,
  isScrollContainer,
  loadRules,
  usedValue,
  type CascadeEnv,
} from './fixtures/cssCascade';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 200, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

/** 自闭合 / 空元素：不入栈，否则后面的父子关系会整体错位 */
const VOID = new Set([
  'area',
  'base',
  'br',
  'col',
  'embed',
  'hr',
  'img',
  'input',
  'link',
  'meta',
  'param',
  'source',
  'track',
  'wbr',
]);

/**
 * 极简标签扫描：返回每个带 class 的元素及其祖先链（由内到外的「标签.类名」）。
 * 只用于回答「X 是不是 Y 的直接子元素」，不做属性解析以外的任何事。
 */
function elementsWithAncestors(html: string): { tag: string; cls: string; parent: string }[] {
  const body = html.slice(html.indexOf('<body'));
  const out: { tag: string; cls: string; parent: string }[] = [];
  const stack: string[] = [];
  const re = /<!--[\s\S]*?-->|<(\/?)([a-zA-Z][a-zA-Z0-9-]*)((?:"[^"]*"|'[^']*'|[^>"'])*?)(\/?)>/g;
  for (const m of body.matchAll(re)) {
    if (m[0].startsWith('<!--')) continue;
    const [, closing, rawTag, attrs = '', selfClose] = m;
    const tag = rawTag!.toLowerCase();
    if (closing) {
      const at = stack.lastIndexOf(tag);
      if (at >= 0) stack.length = at;
      continue;
    }
    const cls = /\sclass="([^"]*)"/.exec(attrs)?.[1] ?? '';
    if (cls) out.push({ tag, cls, parent: stack[stack.length - 1] ?? '' });
    if (!VOID.has(tag) && !selfClose) stack.push(tag);
  }
  return out;
}

/**
 * 取包含全部给定声明的那个规则块（选择器列表 + 块体）；用于把「名单」从 CSS 里读出来。
 * 先剥注释：`/* … *\/` 紧贴在选择器前面时会被当成选择器的一部分。
 */
function ruleWith(
  css: string,
  decls: readonly string[],
): { selectors: string[]; body: string } | null {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, '');
  for (const m of clean.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const body = m[2] ?? '';
    if (!decls.every((d) => body.includes(d))) continue;
    return {
      selectors: (m[1] ?? '')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
      body,
    };
  }
  return null;
}

test('卡组库的行展开（分析 / 编辑）时由内容撑高 —— 写死 height 会溢出 200+px', () => {
  const tokens = read('src/renderer/styles/components-main.css');
  const at = tokens.indexOf('.decklib-item {');
  assert.ok(at > 0, 'components-main.css 缺 .decklib-item');
  const block = tokens.slice(at, tokens.indexOf('}', at));
  // 分析面板与编辑表单都是追加进 .decklib-body 的，行盒必须是下限而非定值
  assert.doesNotMatch(block, /(^|[^-])height:\s*\d+px/m, '.decklib-item 不得写死 height');
  assert.match(block, /min-height:\s*56px/, '.decklib-item 缺 min-height');
  assert.match(tokens, /\.decklib-item\.is-expanded/, '缺展开态规则');
  // 展开态靠 TS 挂类名，漏了的话行会长高但左侧职业方块吊在正中
  const ts = read('src/renderer/src/appDeckLib.ts');
  assert.match(ts, /classList\.toggle\(\s*'is-expanded'/, 'appDeckLib 未挂 is-expanded');
});

test('浅色皮肤：卡图行上的白字都要有底片，一个类名都不能漏', () => {
  // 卡牌行基组两窗共用（主窗 .hm-cardrow / .deck-row 也吃它），留在 tokens.css
  // （.pop-rel-row / .mull-row 两个无来源的类 2026-09-23 D1-15 删掉，基组剩 .row / .hm-cardrow / .secret-row）
  const tokens = read('src/renderer/styles/tokens.css');
  // 卡牌行基组：全表唯一同时写这两条的块
  const base = ruleWith(tokens, [
    'color: var(--hm-text-on-tile)',
    'background-position: right center',
  ]);
  assert.ok(base, '找不到卡牌行基组（.row / .hm-cardrow / …）');
  assert.ok(base!.selectors.length >= 3, `基组只有 ${base!.selectors.length} 个选择器，扫描不作数`);
  const light = ruleWith(tokens, ['background: var(--hm-tile-text-bg)']);
  assert.ok(light, '找不到浅色底片规则');
  // .deck-row 只定义了自定义属性，但实测计算色同样是白字（主窗卡组页 / 竞技场参考列表），
  // 所以它也必须在名单里 —— 这正是当初漏掉、导致浅色皮肤下卡名整列不可见的那个。
  const missing = [...base!.selectors, '.deck-row'].filter(
    (k) => !light!.selectors.includes(`html[data-base='light'] ${k} .name > span`),
  );
  assert.deepEqual(missing, [], '这些卡图行在浅色皮肤下是白字无底片，卡名会看不见：');
});

test('设置行的高度由内容决定 —— 别被悬浮层那条定高的 .row 钉住', () => {
  const tokens = read('src/renderer/styles/components-main.css');
  // 行高下限单源：main.css 要用同一个变量把 .row 的定高顶回去
  const rowAt = tokens.indexOf('.setting-row {');
  assert.ok(rowAt > 0, 'components-main.css 缺 .setting-row');
  const rowBlock = tokens.slice(rowAt, tokens.indexOf('}', rowAt));
  assert.match(rowBlock, /--setting-row-h:\s*\d+px/, '.setting-row 缺 --setting-row-h 单源');
  assert.match(rowBlock, /min-height:\s*var\(--setting-row-h\)/, '.setting-row 未用该变量');

  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('.settings .row {');
  assert.ok(at > 0, 'main.css 缺 .settings .row 还原块');
  const block = main.slice(at, main.indexOf('}', at));
  // tokens.css 的 .row 同时写了 height 与 min-height: 0，两条都要顶回去，少一条都不够
  assert.match(block, /height:\s*auto/, '.settings .row 必须把 .row 的定高还原成 auto');
  assert.match(
    block,
    /min-height:\s*var\(--setting-row-h\)/,
    '.settings .row 必须把 .row 的 min-height: 0 顶回 --setting-row-h',
  );
});

test('粘顶三件套只有 .is-sticky 一个出处 —— 复制一份就等于绕开了取消规则', () => {
  const tokens = read('src/renderer/styles/components-main.css');
  const at = tokens.indexOf('.is-sticky {');
  assert.ok(at > 0, 'components-main.css 缺 .is-sticky');
  const block = tokens.slice(at, tokens.indexOf('}', at));
  for (const decl of [
    'position: sticky',
    'top: calc(var(--hm-page-head-h) + var(--hm-tab-gap))',
    'align-self: start',
  ])
    assert.ok(block.includes(decl), `.is-sticky 缺 ${decl}`);

  // .settings-nav 曾经把这三条抄了一份（却没挂类名），窄屏取消规则因此扫不到它
  const navAt = tokens.indexOf('.settings-nav {');
  assert.ok(navAt > 0, 'components-main.css 缺 .settings-nav');
  const navBlock = tokens.slice(navAt, tokens.indexOf('}', navAt));
  assert.doesNotMatch(
    navBlock,
    /position:\s*sticky/,
    '.settings-nav 不得自带 position: sticky —— 粘顶请挂 .is-sticky 类，别复制声明',
  );
});

/**
 * 取 main.css 里某条容器查询的块体（从行首的 at-rule 到块尾的顶格 `}`）。
 * 按行首匹配而不是 indexOf：注释里提到断点时（「见 @container (max-width: …)」）不能被当成规则本身——
 * r5-uicss 的 D2-30 用例就栽在这里：indexOf 命中了注释，切出来的是上一条 1099 块。
 */
function containerBlock(css: string, query: string): string {
  const esc = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const m = new RegExp(`^@container ${esc} \\{\\n`, 'm').exec(css);
  if (!m) return '';
  const end = css.indexOf('\n}\n', m.index);
  return css.slice(m.index, end < 0 ? css.length : end);
}

test('窄屏取消粘顶的规则确实存在（其余页 ≤1099），卡组库 / 战绩之类的页面不受 D2-30 断点下调影响', () => {
  const main = read('src/renderer/styles/main.css');
  const query = containerBlock(main, '(max-width: 1099px)');
  assert.ok(query, 'main.css 缺窄屏容器查询');
  assert.match(query, /\.is-sticky\s*\{\s*position:\s*static/, '窄屏未取消粘顶');
  // D2-30 #1+#8：卡组 / 竞技场 / 设置三页断点降到 780，此处必须排除它们，
  // 否则两条规则会在 780–1099 区间同时命中、打架
  for (const id of ['#tab-deck', '#tab-arena', '#tab-settings'])
    assert.match(
      query,
      new RegExp(`:not\\(${id}\\)`),
      `1099px 断点必须排除 ${id}——它已降到 780（D2-30 #1+#8）`,
    );
});

test('D2-30 #1+#8：卡组 / 竞技场 / 设置三页的两列断点降到 780（出厂 1000×700 即两列），设置页单列改横排的规则挪到同一断点', () => {
  const main = read('src/renderer/styles/main.css');
  // 用户 2026-09-24 拍板 900 → 780：旧阈值不得残留成真规则
  for (const stale of ['(min-width: 900px)', '(max-width: 899px)'])
    assert.equal(containerBlock(main, stale), '', `D2-30 旧断点 ${stale} 还在`);

  // ≥780 两列网格（原 ≥1100，r5 先降到 900）
  const wideBlock = containerBlock(main, '(min-width: 780px)');
  assert.ok(wideBlock, 'main.css 缺 D2-30 的 ≥780 两列网格断点');
  for (const sel of [
    '#tab-settings:not(:has(.settings-nav.hidden))',
    '#tab-settings:not(:has(.settings-nav.hidden)) > .settings-nav',
    '#tab-settings:not(:has(.settings-nav.hidden)) > .settings',
  ])
    assert.ok(wideBlock.includes(sel), `D2-30：≥780 断点缺 ${sel}`);
  // 正文列必须能压到内容宽以下（minmax(0, 1fr)），否则 780 宽时长行把导航挤扁 / 顶出横向滚动
  assert.match(
    wideBlock,
    /grid-template-columns:\s*168px minmax\(0, 1fr\)/,
    'D2-30：设置页两列的正文列必须是 minmax(0, 1fr)',
  );

  // ≤779 单列折叠 + 设置页横排导航（原挂在 ≤1099）
  const narrowBlock = containerBlock(main, '(max-width: 779px)');
  assert.ok(narrowBlock, 'main.css 缺 D2-30 的 ≤779 单列折叠断点');
  for (const sel of [
    '#tab-deck > .col-7',
    '#tab-deck > .col-5',
    '#tab-arena > .col-8',
    '#tab-arena > .col-4',
    '#tab-settings > .col-8',
    '#tab-settings > .col-4',
  ])
    assert.ok(narrowBlock.includes(sel), `D2-30：≤779 断点缺 ${sel}`);
  assert.match(
    narrowBlock,
    /#tab-deck > \.is-sticky,\s*\n\s*#tab-arena > \.is-sticky,\s*\n\s*#tab-settings > \.is-sticky\s*\{\s*position:\s*static/,
    'D2-30：≤779 断点未取消这三页的粘顶',
  );
  // 单列后左栏竖着摆会在正文上方白占一屏三分之一；.nav-btn 基础规则是 width:100%，
  // 横排时必须一并放开，否则 flex-wrap 每行只放得下一枚
  assert.match(
    narrowBlock,
    /#tab-settings > \.settings-nav\b[\s\S]*?flex-direction:\s*row/,
    'D2-30：≤779 断点里设置页左栏未改横排',
  );
  assert.match(
    narrowBlock,
    /#tab-settings > \.settings-nav \.nav-btn\b[\s\S]*?width:\s*auto/,
    'D2-30：横排未放开按钮宽度',
  );
});

test('D2-30（780 口径）/ IR2-E-02：窄栏里的定宽件放开——设置行说明另起一行，竞技场职业榜只让细条让位、职业名不截断', () => {
  const main = read('src/renderer/styles/main.css');
  // 设置页正文 ≤1099 时只剩约 500–820px：说明（flex:1、min-width:0）夹在不折行标签与 240px 下拉
  // 之间会被挤成几十像素宽的竖条，必须允许换行、说明占满整行；列式行本就竖排，不在此列
  const wrapAt = main.search(
    /^@container \(max-width: 1099px\) \{\n\s*#tab-settings \.setting-row/m,
  );
  assert.ok(wrapAt > 0, 'main.css 缺设置行 ≤1099 换行规则');
  const wrapBlock = main.slice(wrapAt, main.indexOf('\n}\n', wrapAt));
  assert.match(
    wrapBlock,
    /#tab-settings \.setting-row:not\(\.col\)\s*\{[^}]*flex-wrap:\s*wrap/,
    '设置行窄宽下未允许换行',
  );
  assert.match(
    wrapBlock,
    /#tab-settings \.setting-row:not\(\.col\) > \.hnt\s*\{[^}]*flex-basis:\s*100%/,
    '设置行说明窄宽下未另起一行',
  );

  // 竞技场右栏 780 时约 231px（卡内约 200）：名次 16 + tile 20 + 胜率 + 间距 + 定宽 100 的细条已超出
  const rule = (sel: string): string => {
    const at = main.indexOf(`\n${sel} {`);
    assert.ok(at >= 0, `main.css 缺 ${sel}`);
    return main.slice(at, main.indexOf('}', at)).replace(/\/\*[\s\S]*?\*\//g, '');
  };
  const track = rule('.arena-ladder-track');
  assert.doesNotMatch(track, /flex:\s*none|(?<!-)width:\s*100px/, '职业榜细条仍是不可收缩的 100px');
  assert.match(track, /min-width:\s*\d+px/, '职业榜细条收缩要有下限');
  assert.match(
    track,
    /flex:\s*0 [1-9]\d* 100px/,
    '挤不下时由细条让宽（flex-shrink > 0，100px 为上限）',
  );
  // IR2-E-02：职业名原是 `1 1 auto`，与细条按「basis × shrink」分摊溢出量——每行少分 1px 就出省略号，
  // 细条却还剩 47–87px（出厂 1000×700 下 11 行全截）。职业名必须不参与收缩，只让细条缩到下限。
  // 真实排版下「职业名 scrollWidth <= clientWidth」由 scripts/cascade-smoke 的 IR2-E-02 兜底。
  const name = rule('.arena-ladder-name');
  assert.match(name, /flex:\s*1 0 auto/, 'IR2-E-02：职业名须按内容宽、不参与收缩（flex-shrink:0）');
  assert.match(name, /white-space:\s*nowrap/, '职业名不得折行');
});

test('挂了 .is-sticky 的节点必须是 .tab 的直接子元素 —— 否则取消规则够不着它', () => {
  const els = elementsWithAncestors(read('src/renderer/index.html'));
  assert.ok(els.length > 300, `只扫到 ${els.length} 个带 class 的元素，扫描不作数`);
  const sticky = els.filter((e) => e.cls.split(/\s+/).includes('is-sticky'));
  assert.ok(sticky.length >= 4, `只扫到 ${sticky.length} 个 .is-sticky，扫描不作数`);
  const strays = sticky.filter((e) => e.parent !== 'section');
  assert.deepEqual(
    strays.map((e) => `<${e.tag} class="${e.cls}">`),
    [],
    '这些 .is-sticky 不是 .tab（<section class="tab">）的直接子元素，窄屏取消规则扫不到，\n' +
      '会在没人给它预留槽位的情况下粘在正文上：',
  );
  // 设置页左栏必须挂上类名（它正是当初漏挂、导致整页糊在一起的那个）
  const nav = els.find((e) => e.cls.includes('settings-nav') && e.tag === 'nav');
  assert.ok(nav, 'index.html 缺 <nav class="settings-nav">');
  assert.ok(nav!.cls.split(/\s+/).includes('is-sticky'), '.settings-nav 必须挂 .is-sticky');
});

test('卡图按行高等比贴右 + .shade 咬住 art 左缘（Firestone 认牌口径）', () => {
  // 口径沿革（真机反馈三次，悬浮层与主窗最终分开锁）：
  //   2026-09-15  报障「卡牌只有一半插画」→ 改 cover（9673a0e），并在本文件锁住 cover。
  //   2026-09-17  报障「展示不清晰、很难看清牌」，附 Firestone 记牌器图示 → 用户拍板 auto 100%。
  //   2026-09-19  主窗卡组页报障「插图应该占据一整行」→ 主窗 .deck-row 改回 cover；悬浮层不动。
  // cover 是按行宽铺满：tile 原图 256×59 先按 280px 行宽放大到约 64px 高，再纵切掉 58%，
  // 整行铺是铺满了，剩下的却只是一截认不出卡的色带。auto 100% 按行高等比贴右，露出的
  // 就是原画本身（行高 30 → 130px 宽），左侧留给名牌区 —— 与图示的 Firestone 同构。
  // 主窗卡组行远宽于 280，auto 100% 会在中间留下大块空档，所以主窗单独走 cover。
  //
  // 「左边一半没有画面」那次报障之所以成立，是因为当时的 .shade 站点是百分比写死的
  // （.98@34% → .6@70% → .06），淡出位置与 art 左缘对不上，看上去就是「图到这儿断了」。
  // 所以本条把两件事一起锁住：铺法是 auto 100%，且 .shade 的站点以 --art-w 为基准
  // ——只锁前者、丢了后者，就会退回那次报障的观感。
  // 这一条刻意留作源码锁：它锁的是「CSS 里那两条声明长什么样」，而 happy-dom 不跑层叠 /
  // 不算背景铺法，DOM 断言拿不到 background-size 的最终值，换成行为测试只会变成假绿。
  const tokens = read('src/renderer/styles/tokens.css');
  // 锚点挑「同时写了 background-position 的那一组」——`.hm-cardrow,` 在本文件出现两次，
  // 前一处只定义 --row-h / --gem-w 之类的自定义属性，不是卡图铺法所在的基组
  const at = tokens.indexOf('background-position: right center');
  assert.ok(at > 0, 'tokens.css 缺卡牌行基组的 background-position');
  const block = tokens.slice(at, tokens.indexOf('\n}', at));
  assert.ok(block.length > 20, '卡牌行基组规则体扫空了，断言不作数');
  assert.match(block, /background-size:\s*auto 100%/, '悬浮层卡行必须 auto 100%（认牌口径）');
  assert.doesNotMatch(block, /background-size:\s*cover/, '卡行不得回到 cover（纵切 58% 认不出牌）');

  // .shade：站点必须按 --art-w 算，且 --art-w 必须由 --row-h 推出（行高一改就跟着走）
  const shadeAt = tokens.indexOf('.row .shade,');
  assert.ok(shadeAt > 0, 'tokens.css 缺 `.row .shade` 基组');
  const shade = tokens.slice(shadeAt, tokens.indexOf('\n}', shadeAt));
  assert.ok(shade.includes('linear-gradient'), '.shade 规则体扫空了，断言不作数');
  assert.match(
    shade,
    /--art-w:\s*calc\(var\(--row-h\)[^;]*256[^;]*59[^;]*\)/,
    '--art-w 必须按 行高 × 256/59 推出（tile 原图尺寸）',
  );
  const stops = shade.match(/var\(--art-w\)/g) ?? [];
  assert.ok(
    stops.length >= 3,
    `.shade 的渐变站点只有 ${stops.length} 处引用 --art-w，淡出位置咬不住 art 左缘`,
  );

  const main = read('src/renderer/styles/main.css');
  const dr = main.indexOf('.deck-row {');
  assert.ok(dr > 0, 'main.css 缺 .deck-row');
  const drBlock = main.slice(dr, main.indexOf('\n}', dr));
  assert.ok(drBlock.includes('background-size'), '.deck-row 规则体扫空了，断言不作数');
  // 2026-09-19 主窗卡组页报障「插图应该占据一整行」：宽行上 auto 100% 只剩右侧一小条。
  // 悬浮层继续锁 auto 100%；主窗 .deck-row 改为 cover，且 .shade 的 --art-w 跟行宽走。
  assert.match(drBlock, /background-size:\s*cover/, '主窗卡组行必须 cover 铺满整行');
  assert.doesNotMatch(drBlock, /background-size:\s*auto 100%/, '主窗卡组行不得退回 auto 100%');
  assert.doesNotMatch(drBlock, /background-size:\s*auto 210%/, '主窗卡组行不得回到 auto 210%');
  const drShade = main.indexOf('.deck-row > .shade');
  assert.ok(drShade > 0, 'main.css 缺 .deck-row > .shade（铺满后淡出必须跟行宽）');
  const drShadeBlock = main.slice(drShade, main.indexOf('\n}', drShade));
  assert.match(drShadeBlock, /--art-w:\s*100%/, '主窗卡组行 .shade 必须按整行宽淡出');
});

test('状态页结论条：放不下时按钮行先折到第二行，文案按真实宽度参与换行、不被挤成竖排，超长两行后省略（IR2-E-01 / IR-H-02）', () => {
  // 这里只锁「换行判断按文案真实宽度做」的几条关键声明；真实排版下的行为（820×600 中文 /
  // 1000×700 英文 / 多错误态中英：文案可见宽 ≥ 文本宽或 ≥60% 且错误原因与计数可见、最多两行、
  // 图标与文案同一行）由 scripts/cascade-smoke 的 IR2-E-01 与 IR-H-02 两条兜底——happy-dom 不排版。
  const css = read('src/renderer/styles/components-main.css');
  const rule = (sel: string): string => {
    const at = css.indexOf(`\n${sel} {`);
    assert.ok(at >= 0, `components-main.css 缺 ${sel}`);
    const body = css.slice(at, css.indexOf('\n}', at)).replace(/\/\*[\s\S]*?\*\//g, '');
    assert.ok(body.length > 20, `${sel} 规则体扫空了，断言不作数`);
    return body;
  };
  const hero = rule('.status-hero');
  assert.match(hero, /flex-wrap:\s*wrap/, '结论条必须允许换行：放不下时按钮行整体折到第二行');
  // 两行文案时图标对齐首行（配合图标 margin-top / 文案 padding-top 对到 32px 按钮中线）
  assert.match(hero, /align-items:\s*flex-start/, '结论条各项须顶端对齐（两行文案时图标对齐首行）');

  const lead = rule('.status-hero .lead');
  // IR2-E-01：basis 0 让文案的假想宽度恒为 0——按钮行永远排得进第一行，代价全转给文案
  // （820×600 中文只剩 15px、1000×700 英文 98px）。basis 必须是 auto（文案本身宽）。
  assert.doesNotMatch(
    lead,
    /flex:\s*1 1 0(px)?\s*;/,
    'IR2-E-01：flex-basis 不得是 0——换行判断看不到文案宽度，按钮行永远不折、文案被挤到只剩一个字',
  );
  assert.match(lead, /flex:\s*1 1 auto;/, 'IR2-E-01：文案须按真实宽度参与换行判断（basis:auto）');
  // IR-H-02（r1）：长文案的假想宽度不能超过「行宽 − 图标 28 − 间距 12」，否则会被单独挤到第二行、
  // 图标留在第一行。有了这个上限，文案的实际宽度下限 = min(文案本身宽, 行宽 − 40px)，不会被按钮挤成竖排。
  assert.match(
    lead,
    /max-width:\s*calc\(100% - 40px\)/,
    'IR-H-02（r1）：文案的假想宽度上限须为 行宽 − 图标 − 间距，保证与图标同在第一行',
  );
  assert.match(lead, /min-width:\s*0/, '文案须能在极窄时收缩，不把卡片撑出窗口');
  // 超长：两行后省略（不是单行省略），长串（路径 / 技术串）可任意断开
  assert.match(lead, /display:\s*-webkit-box/, '超长文案两行省略需要 display:-webkit-box');
  assert.match(
    lead,
    /-webkit-box-orient:\s*vertical/,
    '缺 -webkit-box-orient:vertical，行数截断不生效',
  );
  assert.match(lead, /-webkit-line-clamp:\s*2/, '超长文案须允许两行再省略（IR2-E-01）');
  assert.match(lead, /overflow:\s*hidden/, '缺 overflow:hidden，第三行会露出来');
  assert.match(lead, /overflow-wrap:\s*anywhere/, '长路径 / 技术串须可任意断开，不撑出卡片');
  assert.doesNotMatch(lead, /white-space:\s*nowrap/, '文案不得 nowrap——那会退回单行截断');

  // 折到第二行的按钮行靠右（§5.2「右三按钮」）；同一行时文案已撑满，margin-left:auto 为 0
  assert.match(rule('.status-hero > .btn-row'), /margin-left:\s*auto/, '按钮行折到第二行时应靠右');
});

test('IR-H-03：toast 正文允许任意位置折行，不许无空格长串（备份路径）横向溢出压住撤销键', () => {
  const css = read('src/renderer/styles/components-main.css');
  const at = css.indexOf('.toast .txt {');
  assert.ok(at > 0, 'components-main.css 缺 .toast .txt');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 10, '.toast .txt 规则体扫空了，断言不作数');
  assert.match(block, /min-width:\s*0/, '.toast .txt 必须能收缩到 0，否则下面的折行无效');
  assert.match(
    block,
    /overflow-wrap:\s*anywhere/,
    'IR-H-03：缺 overflow-wrap:anywhere——备份路径这类无空格长串会横向溢出，压在「撤销」按钮下并越出 toast',
  );
});

test('IR-H-03-r1：设置页「清除全部战绩」的行内结果消息同样允许任意位置折行，不许备份路径越出卡片右缘', () => {
  const css = read('src/renderer/styles/main.css');
  const at = css.indexOf('#clear-matches-msg {');
  assert.ok(at > 0, 'main.css 缺 #clear-matches-msg 规则');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 10, '#clear-matches-msg 规则体扫空了，断言不作数');
  assert.match(block, /min-width:\s*0/, '#clear-matches-msg 必须能收缩到 0，否则下面的折行无效');
  assert.match(
    block,
    /overflow-wrap:\s*anywhere/,
    'IR-H-03-r1：缺 overflow-wrap:anywhere——与 IR-H-03 同一种毛病，备份路径这类无空格长串会' +
      '横向溢出，越出设置卡右缘（`.btn-row.clear-matches-row` 是 flex 行，行内无空格长串默认不折行）',
  );
});

/* ───────────────────────── IR-H-01：主窗对话框贴左上角 ───────────────────────── */

test('IR-H-01：main.css 的 `* {margin:0}` 会压掉 UA 的 `dialog:modal{margin:auto}`，dialog.hm-modal 必须显式声明居中', () => {
  const reset = read('src/renderer/styles/main.css');
  const resetAt = reset.indexOf('* {');
  assert.ok(resetAt > 0, 'main.css 缺全局 * 清零规则，扫描不作数（回归根因）');
  const resetBlock = reset.slice(resetAt, reset.indexOf('}', resetAt));
  assert.match(resetBlock, /margin:\s*0;/, 'main.css 的全局清零规则变了，IR-H-01 的根因假设不成立');

  const css = read('src/renderer/styles/components-main.css');
  const at = css.indexOf('dialog.hm-modal {');
  assert.ok(at > 0, 'components-main.css 缺 dialog.hm-modal');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 20, 'dialog.hm-modal 规则体扫空了，断言不作数');
  // `dialog.hm-modal`（0-1-1）比 `*`（0-0-0）更具体，显式 margin:auto 能找回 UA 的居中，
  // 不用去动 main.css 的全局清零（那条规则本身没有错——只是压过了它够不到的 UA 默认值）。
  assert.match(
    block,
    /margin:\s*auto;/,
    'dialog.hm-modal 缺显式 margin:auto——所有主窗对话框（关于 / 清除确认 / 恢复说明 / 预设命名 / 删卡组）会贴在视口左上角，盖住侧栏',
  );
});

/* ───────────────────────── IR-E2-02：条形统计数值列对齐 / 溢出 ───────────────────────── */

test('IR-E2-02：.bar-text 挂 .shape 后是 flex 容器，text-align:right 不生效，必须补 justify-content', () => {
  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('.bar-row .bar-text {');
  assert.ok(at > 0, 'main.css 缺 .bar-row .bar-text');
  const block = main.slice(at, main.indexOf('\n}', at));
  assert.ok(block.length > 20, '.bar-row .bar-text 规则体扫空了，断言不作数');
  assert.match(
    block,
    /justify-content:\s*flex-end/,
    'IR-E2-02：.bar-text 是 .shape（inline-flex），text-align:right 对 flex 子项不生效，' +
      '数字会左对齐——与 main.css 里 .pct.shape 同一种毛病、同一种修法',
  );
});

test('IR-E2-02 / IR-E2-02-r1：条形三列提到 .bar-stats 容器、数值列按内容定宽，各行 subgrid 共用列线；最长数值也不压进度条、四宫格四列不溢出卡片', () => {
  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('\n.bar-stats {');
  assert.ok(at > 0, 'main.css 缺 .bar-stats');
  const block = main.slice(at, main.indexOf('\n}', at + 1));
  assert.ok(block.length > 20, '.bar-stats 规则体扫空了，断言不作数');
  assert.match(block, /display:\s*grid/, '列线要在容器上：.bar-stats 必须是 grid');
  const m =
    /grid-template-columns:\s*minmax\((\d+)px,\s*(\d+)px\)\s+minmax\((\d+)px,\s*1fr\)\s+max-content;/.exec(
      block,
    );
  assert.ok(
    m,
    'IR-E2-02-r1：数值列必须按内容定宽（max-content）——死上限 76px 装不下 `9999-9999 (100%)▲`' +
      `（实宽约 101px），justify-content:flex-end 让它向左溢出压进进度条：${block}`,
  );
  const [labelMin, labelMax, trackMin] = [Number(m[1]), Number(m[2]), Number(m[3])];
  assert.ok(labelMin < labelMax, '标签列 minmax 下限应小于上限');
  // 实测（D2 measure，11px tabular 数字 + ::after 形状符 8px + 2px 间距）：`9999-9999 (100%)▲`
  // 101.1px；两道 8px 列距 + 标签 / 轨道下限 + 这串实宽必须留在四宫格四列单卡内容区（约 213px）内，
  // 否则 1100–1199 宽度会像 D2-11 之前那样把行撑出卡片
  const LONGEST_VALUE_PX = 102;
  const total = labelMin + trackMin + LONGEST_VALUE_PX + 16;
  assert.ok(
    total <= 213,
    `标签 / 轨道下限 + 最长数值 + 列距合计 ${total}px，超出单卡内容区约 213px`,
  );
  // 非条形行（空态 .hint、卡组库 .note / 旧壳标题）占整行，别被塞进第一列
  assert.match(
    main,
    /\.bar-stats > :not\(\.bar-row\) \{\s*grid-column:\s*1 \/ -1;/,
    '.bar-stats 的非条形子项要跨满三列',
  );

  const comp = read('src/renderer/styles/components-main.css');
  const rowAt = comp.indexOf('.bar-stats .bar-row {');
  assert.ok(rowAt > 0, 'components-main.css 缺 .bar-stats .bar-row');
  const row = comp.slice(rowAt, comp.indexOf('\n}', rowAt)).replace(/\/\*[\s\S]*?\*\//g, '');
  assert.match(row, /grid-column:\s*1 \/ -1;/, '每行要跨满容器的三列');
  const cols = [...row.matchAll(/grid-template-columns:\s*([^;]+);/g)].map((x) => x[1]!.trim());
  assert.equal(
    cols.at(-1),
    'subgrid',
    '每行必须以 subgrid 共用容器列线（最后一条生效）——各自一张栅格时数值列逐行定宽，轨道右端对不齐',
  );
  // 不认 subgrid 的旧 WebView 退回前一条：同样不能给数值列死上限
  for (const c of cols.slice(0, -1))
    assert.doesNotMatch(c, /minmax\(\d+px,\s*\d+px\)\s*$/, `退路列宽的数值列不能是死上限：${c}`);
});

test('IR-E2-02：中文数值徽章改半角括号（全角会把 76px 数值列撑得更宽）', () => {
  const zh = JSON.parse(read('locales/zh-CN.json')) as Record<string, string>;
  assert.equal(
    zh['matches.barLine'],
    '{w}-{l} ({rate}%)',
    'zh-CN 的 matches.barLine 应与英文同用半角括号',
  );
  assert.doesNotMatch(zh['matches.barLine']!, /[（）]/, '不得再含全角括号');
});

/* ───────────────────────── R5-X1 / IR-E2-03：表头 sticky 的滚动容器与让位量 ───────────────────────── */

/**
 * `#content` 的内联尺寸（`@container` 量的就是它）：≥1100 一档、1280 宽窗口（≈1084，两列断点之下）、
 * 出厂 1000 宽（≈794）、最小 820 宽（≈614，≤640 页头不再粘顶）。
 */
const CONTENT_WIDTHS = [1500, 1084, 794, 614] as const;
/** 长列表：页头粘顶的宽度下，表头必须以 #content 为滚动容器、吸在页头正下方 */
const LONG_TABLES: readonly string[] = [
  'matches-table',
  'matches-bg-heroes',
  'matches-bg-duo-heroes',
  'matches-mulligan-table',
];

/** `56px` / `0` → 数值；解析不出为 NaN（让下面的比较必然失败并写明原值） */
function pxOf(v: string | undefined): number {
  if (v === undefined) return Number.NaN;
  const t = v.trim();
  if (t === '0') return 0;
  const m = /^(-?[\d.]+)px$/.exec(t);
  return m ? Number(m[1]) : Number.NaN;
}

/*
 * 行为断言（原先两条源码锁只核「写了 overflow-y:hidden」「top 用了 --hm-page-head-h」，把缺陷锁成了规格）：
 * sticky 相对**最近的滚动容器**计算，而 overflow 只有 visible / clip 不建滚动容器（CSS Overflow 3），
 * `overflow-x:auto; overflow-y:hidden` 的包裹照样是滚动容器、自己又从不纵向滚动——85bab62 的
 * `top:56px` 于是成了恒定下推，表头压住首行、从不吸顶（R5-X1：1000×2600 实测 th.top=1999 > 首行 1974）。
 * 这里按宿主真实加载的三张样式表做层叠（fixtures/cssCascade），逐张表、逐个内容区宽度求：
 *   ① 表头最近的滚动容器是谁；② 所在页的页头此时粘不粘顶、多高；③ 表头 top 的使用值。
 * 不变量：滚动容器 = #content 且页头粘顶 → top = 页头高（停在页头正下方）；否则 top = 0。
 * 另外长列表在页头粘顶的宽度下必须以 #content 为滚动容器（吸顶本身生效）。
 * 真实像素（th.top 与页头底 / 首行的相对位置，滚动前后各一次）在 scripts/cascade-smoke 的 IR-E2-03 里量。
 */
test('R5-X1 / IR-E2-03：表头 sticky 的让位量与它真实的滚动容器一致——吸在 #content 的粘顶页头下；包裹若是滚动容器则 top 必须为 0', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const content = document.getElementById('content');
    assert.ok(content, 'index.html 缺 #content');
    const tables = [...document.querySelectorAll('table.table')];
    assert.ok(tables.length >= 5, `只找到 ${tables.length} 张 .table，扫描不作数`);
    const bad: string[] = [];
    let checked = 0;
    for (const containerWidth of CONTENT_WIDTHS) {
      const env: CascadeEnv = { rules, containerWidth };
      // 反证：#content 自己必须是滚动容器，否则「滚动容器 = #content」的判定是空转
      assert.ok(
        isScrollContainer(content, env),
        `@${containerWidth}：#content 不是滚动容器，扫描不作数`,
      );
      for (const table of tables) {
        const label = table.id || describeEl(table);
        if (!table.querySelector('th')) {
          // 原型矩阵的表头由 appMatches/archetypeMatrix.ts 渲染：补一个探针格，层叠只看结构
          const thead = table.querySelector('thead');
          assert.ok(thead, `${label}：既没有 th 也没有 thead`);
          thead.innerHTML = '<tr><th>probe</th></tr>';
        }
        const th = table.querySelector('th');
        assert.ok(th, `${label}：找不到表头格`);
        assert.equal(
          usedValue(th, 'position', env),
          'sticky',
          `${label} @${containerWidth}：表头不再是 sticky`,
        );
        let port = th.parentElement;
        while (port && port !== content && !isScrollContainer(port, env)) port = port.parentElement;
        assert.ok(port, `${label}：表头不在 #content 里`);
        const head = table.closest('.tab')?.querySelector('.page-head');
        assert.ok(head, `${label}：找不到所在页的 .page-head`);
        const headSticky = usedValue(head, 'position', env) === 'sticky';
        const headH = pxOf(usedValue(head, 'height', env));
        assert.ok(headH > 0, `${label} @${containerWidth}：页头高度解析不出，扫描不作数`);
        const top = pxOf(usedValue(th, 'top', env));
        const expected = port === content && headSticky ? headH : 0;
        checked += 1;
        if (top !== expected)
          bad.push(
            `${label} @${containerWidth}：滚动容器 ${describeEl(port)}、页头${headSticky ? '粘顶' : '不粘顶'}，` +
              `th.top=${usedValue(th, 'top', env)} 应为 ${expected}px`,
          );
        if (headSticky && LONG_TABLES.includes(table.id) && port !== content)
          bad.push(
            `${label} @${containerWidth}：页头粘顶时表头的滚动容器应是 #content，实为 ${describeEl(port)}` +
              '（它从不纵向滚动，表头吸不住顶）',
          );
      }
    }
    assert.ok(checked >= 20, `只核算了 ${checked} 组，扫描不作数`);
    assert.deepEqual(bad, [], '表头 sticky 的让位量与滚动容器对不上（压行 / 不吸顶）：');
  });
});

/* ───────────────────────── IR-E2-11：筛选下拉定宽裁英文长选项 ───────────────────────── */

test('IR-E2-11：.fb-field select 改 auto 宽度 + 上下限，不再是裁字的定宽 120px', () => {
  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('.fb-field > select {');
  assert.ok(at > 0, 'main.css 缺 .fb-field > select');
  const block = main.slice(at, main.indexOf('\n}', at));
  assert.ok(block.length > 10, '.fb-field > select 规则体扫空了，断言不作数');
  assert.match(block, /width:\s*auto/, 'select 必须是 auto 宽度，不能再钉死 120px');
  assert.match(block, /min-width:\s*120px/, '下限仍要保住短选项（如中文）不至于太窄');
  assert.match(block, /max-width:\s*200px/, '上限避免过宽');
  // input 那半不受影响（日期一类仍要固定宽）
  const inputAt = main.indexOf('.fb-field > input {');
  assert.ok(inputAt > 0, 'main.css 缺 .fb-field > input');
  const inputBlock = main.slice(inputAt, main.indexOf('\n}', inputAt));
  assert.match(inputBlock, /width:\s*120px/, '.fb-field > input 应保持定宽，本条只改 select');
});

/* ───────────────────────── IR-H2-03：外观预览的迷你悬浮面板被裁 ───────────────────────── */

test('IR-H2-03：.skin-prev-wrap 必须是块级——appSettings.box() 建的是 <span>，行内元素上 width/height:100% 不生效', () => {
  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('.skin-prev-wrap {');
  assert.ok(at > 0, 'main.css 缺 .skin-prev-wrap');
  const block = main.slice(at, main.indexOf('\n}', at));
  assert.ok(block.length > 10, '.skin-prev-wrap 规则体扫空了，断言不作数');
  assert.match(
    block,
    /display:\s*block/,
    'IR-H2-03：缺 display:block——包裹层是 <span>，不显式转块级的话 width/height:100% 不生效，' +
      '塌成 0×0，绝对定位的 .skin-prev-panel 会以它为参照落到预览框外侧被裁',
  );

  const ts = read('src/renderer/src/appSettings.ts');
  assert.match(
    ts,
    /function box\([\s\S]{0,160}createElement\('span'\)/,
    '前提假设（appSettings.box 建 <span>）已经不成立，本条注释 / 修法需要重新核实',
  );
});

/* ───────────────────────── IR-H2-05：卡组页元信息 chip 零间距 ───────────────────────── */

test('IR-H2-05：.deck-meta-rest 必须有自己的 flex + gap，appDeck 塞进去的 chip 才不会首尾相接', () => {
  const main = read('src/renderer/styles/main.css');
  const at = main.indexOf('.deck-meta-rest {');
  assert.ok(at > 0, 'main.css 缺 .deck-meta-rest 规则（appDeck.fillDeckMetaRest 的宿主）');
  const block = main.slice(at, main.indexOf('\n}', at));
  assert.ok(block.length > 10, '.deck-meta-rest 规则体扫空了，断言不作数');
  assert.match(block, /display:\s*inline-flex/, '.deck-meta-rest 必须是 flex 容器才谈得上 gap');
  assert.match(block, /gap:\s*4px/, '.deck-meta-rest 缺 gap，chip 之间零间距');
  assert.match(
    block,
    /align-items:\s*center/,
    '.deck-meta-rest 缺 align-items:center，带图标的 chip 会用默认基线对齐、跟邻居错位',
  );
});

/* ───────────────────────── IR-H2-13：设置行按钮比输入框低 5px ───────────────────────── */

test('IR-H2-13：.setting-row .ctl input 必须清掉全局 10px 下外边距，否则同行按钮比输入框低', () => {
  const css = read('src/renderer/styles/components-main.css');
  const at = css.indexOf('.setting-row .ctl input {');
  assert.ok(at > 0, 'components-main.css 缺 .setting-row .ctl input');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 5, '.setting-row .ctl input 规则体扫空了，断言不作数');
  assert.match(block, /margin-bottom:\s*0/, '缺 margin-bottom:0');

  // 前提：main.css 那条全局 10px 下外边距（P2-25 锁定）没被动过，否则本条修法失去意义
  const main = read('src/renderer/styles/main.css');
  assert.match(
    main,
    /textarea,\s*\ninput\[type='text'\],\s*\ninput\[type='password'\],\s*\ninput\[type='number'\],\s*\ninput\[type='search'\] \{\s*\n\s*margin-bottom:\s*10px;/,
    'IR-H2-13 的前提（全局 input 10px margin-bottom）已经变了，需要重新核实这条修法是否还成立',
  );
});

/* ───────────────────────── IR-H2-12：首启第 5 步说明与按钮错位 ───────────────────────── */

test('IR-H2-12：.seg-help 改右对齐竖排，别再用 grid-auto-flow:column 从卡片左缘横铺两句', () => {
  const css = read('src/renderer/styles/components-main.css');
  const at = css.indexOf('.seg-help {');
  assert.ok(at > 0, 'components-main.css 缺 .seg-help');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 10, '.seg-help 规则体扫空了，断言不作数');
  assert.doesNotMatch(
    block,
    /grid-auto-flow:\s*column/,
    'IR-H2-12：grid-auto-flow:column 会让两句说明各自撑满内容宽度、从卡片左缘起铺，' +
      '够不到最右侧的分段按钮组',
  );
  assert.match(block, /align-items:\s*flex-end/, '缺 align-items:flex-end——两句说明应贴右缘');
  assert.match(block, /text-align:\s*right/, '缺 text-align:right');
});

/* ───────────────────────── UI-18-r1：主窗专有组件的 forced-colors 兜底 ───────────────────────── */

/** 按花括号配对取出 `@media (forced-colors: active) { … }` 段的正文（与 overlayUiLocks.test.ts 同写法）。 */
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

test('UI-18-r1：主窗专有组件（侧栏导航当前项 / 分段选中项 / 状态页结论条）补 forced-colors 兜底', () => {
  const COMP = 'src/renderer/styles/components-main.css';
  const block = forcedColorsBlock(read(COMP), COMP);
  for (const sel of [
    ".nav-btn[aria-current='page'],",
    '.nav-btn.active {',
    ".seg > [aria-checked='true'],",
    '.seg > .on {',
    '.status-hero {',
  ]) {
    assert.ok(block.includes(sel), `forced-colors 段漏了 ${sel}`);
  }
  assert.match(block, /outline:\s*2px solid Highlight/, '侧栏当前项应改 outline + 系统色');
  assert.match(block, /border-left:\s*3px solid Highlight/, '状态页结论条应有醒目左边框');
});

test('UI-18-r2：forced-colors 下开关用系统色自绘（轨道描边 + knob 着色、开 / 关两态可分），滑杆轨道与皮肤选中卡不再消失', () => {
  const MAIN = 'src/renderer/styles/main.css';
  const main = read(MAIN);
  const block = forcedColorsBlock(main, MAIN);
  /** 取 forced-colors 段里某条规则的声明体；找不到就失败 */
  const rule = (css: string, sel: string): string => {
    const at = css.indexOf(`${sel} {`);
    assert.ok(at >= 0, `forced-colors 段漏了 ${sel}`);
    return css.slice(at, css.indexOf('}', at));
  };
  const offTrack = rule(block, '  .switch-knob');
  const offKnob = rule(block, '  .switch-knob::after');
  const onTrack = rule(block, '  .switch input:checked + .switch-knob');
  const onKnob = rule(block, '  .switch input:checked + .switch-knob::after');
  // 整件退出强制配色，否则轨道与 knob 的背景都会被换成 Canvas（真实仿真：整件不可见）
  assert.match(offTrack, /forced-color-adjust:\s*none/, '开关要退出强制配色后自绘');
  const sys = (body: string, prop: string): string => {
    const m = new RegExp(`${prop}:\\s*([A-Za-z]+);`).exec(body);
    assert.ok(m, `缺 ${prop}（系统色关键字）：${body}`);
    return m[1]!;
  };
  const SYSTEM =
    /^(Canvas|CanvasText|ButtonText|ButtonFace|ButtonBorder|Highlight|HighlightText|GrayText)$/;
  const offTrackBg = sys(offTrack, 'background');
  const offRing = sys(offTrack, 'border-color');
  const offDot = sys(offKnob, 'background');
  const onTrackBg = sys(onTrack, 'background');
  const onDot = sys(onKnob, 'background');
  for (const c of [offTrackBg, offRing, offDot, onTrackBg, onDot])
    assert.match(c, SYSTEM, `forced-colors 下只能用系统色：${c}`);
  // 轨道轮廓与 knob 都必须和轨道底不同色，否则同色融成一片
  assert.notEqual(offRing, offTrackBg, '关态描边与轨道底同色，轮廓看不见');
  assert.notEqual(offDot, offTrackBg, '关态 knob 与轨道底同色');
  assert.notEqual(onDot, onTrackBg, '开态 knob 与轨道底同色');
  // 开 / 关两态除了 knob 位置，轨道底也要不同
  assert.notEqual(onTrackBg, offTrackBg, '开 / 关两态轨道底同色，状态只剩 knob 位置');
  // 描边要有宽度：常态规则本身得有 1px 实线（forced-colors 段只改颜色）
  const baseAt = main.indexOf('\n.switch-knob {');
  assert.ok(baseAt > 0, 'main.css 缺 .switch-knob');
  assert.match(
    main.slice(baseAt, main.indexOf('}', baseAt)),
    /border:\s*1px solid/,
    '.switch-knob 常态缺 1px 描边，forced-colors 段的 border-color 无处落脚',
  );
  // 同特异性按先后定胜负：forced-colors 段必须写在 main.css 开关常态规则之后
  const lastBase = main.indexOf('\n.switch input:disabled + .switch-knob {');
  assert.ok(lastBase > 0, 'main.css 缺开关禁用态规则');
  assert.ok(
    main.indexOf('@media (forced-colors: active) {') > lastBase,
    'forced-colors 段写在开关常态规则之前，会被同特异性的常态规则压回去',
  );
  assert.match(
    rule(block, '  .switch input:disabled + .switch-knob'),
    /border-color:\s*GrayText/,
    '禁用态用 GrayText 标出',
  );

  // 同一次仿真里一并露出的两处（常态规则在 components-main.css）
  const COMP = 'src/renderer/styles/components-main.css';
  const comp = forcedColorsBlock(read(COMP), COMP);
  const range = rule(comp, "  .range-wrap input[type='range']");
  assert.match(
    range,
    /forced-color-adjust:\s*none/,
    '滑杆轨道是渐变，forced-colors 下会被整条丢掉',
  );
  assert.match(range, /Highlight/, '滑杆已填段用系统色重画');
  assert.match(
    rule(comp, '  .skin-card.selected .thumb'),
    /outline:\s*2px solid Highlight/,
    '皮肤画廊选中卡只靠 box-shadow，forced-colors 下与未选卡无差',
  );
});

/* ───────────────────────── IR-E-07：普通模式设置页左侧空 168px 列 ───────────────────────── */

test('IR-E-07：D2-18 的两列网格只在左栏导航真的可见时生效，普通模式（导航挂 .hidden）不该留出空列', () => {
  const css = read('src/renderer/styles/main.css');
  const at = css.indexOf('#tab-settings');
  assert.ok(at > 0, 'main.css 缺 #tab-settings 的两列网格规则（D2-18）');
  const block = css.slice(at, css.indexOf('@container (max-width: 1099px)', at));
  assert.ok(block.length > 40, '#tab-settings 规则体扫空了，断言不作数');
  for (const sel of [
    '#tab-settings:not(:has(.settings-nav.hidden))',
    '#tab-settings:not(:has(.settings-nav.hidden)) > .settings-nav',
    '#tab-settings:not(:has(.settings-nav.hidden)) > .settings',
  ]) {
    assert.ok(
      block.includes(sel),
      `IR-E-07：${sel} 缺失——普通模式下 .settings-nav 挂 .hidden 时，两列网格仍会生效，` +
        `.settings 被摁进第 2 列，第 1 列（168px）没人占用，卡片整体偏右`,
    );
  }
});
