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

test('窄屏取消粘顶的规则确实存在，且 .settings-nav 在单列下改横排', () => {
  const main = read('src/renderer/styles/main.css');
  const qAt = main.indexOf('@container (max-width: 1099px)');
  assert.ok(qAt > 0, 'main.css 缺窄屏容器查询');
  const query = main.slice(qAt, main.indexOf('\n}\n', qAt));
  assert.match(query, /\.tab > \.is-sticky\s*\{\s*position:\s*static/, '窄屏未取消粘顶');
  // 单列后左栏竖着摆会在正文上方白占一屏三分之一；.nav-btn 基础规则是 width:100%，
  // 横排时必须一并放开，否则 flex-wrap 每行只放得下一枚
  assert.match(query, /\.tab > \.settings-nav\b[\s\S]*?flex-direction:\s*row/, '窄屏左栏未改横排');
  assert.match(
    query,
    /\.tab > \.settings-nav \.nav-btn\b[\s\S]*?width:\s*auto/,
    '横排未放开按钮宽度',
  );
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

test('状态页结论条文案保持横向，不被按钮挤成竖排；超长时收缩省略而不是溢出卡片（IR-H-02）', () => {
  const css = read('src/renderer/styles/components-main.css');
  const at = css.indexOf('.status-hero .lead {');
  assert.ok(at > 0, 'components-main.css 缺 .status-hero .lead');
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.ok(block.length > 20, '.status-hero .lead 规则体扫空了，断言不作数');
  assert.match(block, /white-space:\s*nowrap/, '结论文案必须 nowrap，否则中文会按单字竖折');
  // IR-H-02 验收打回（r1）：flex-basis 必须是 0，不能是 auto——`.status-hero` 本身
  // flex-wrap:wrap，换行判断按各项的「假想主尺寸」（flex-basis，basis:auto 时取内容宽度）
  // 求和，长错误文案的内容宽度有 900+px，basis:auto 会让 .lead 自己在换行判断阶段就
  // 超出剩余空间、被单独挤到下一行（图标留在第一行、文案独占第二行）。
  // basis:0 让 .lead 的假想尺寸是 0，永远排得进第一行，再靠 flex-grow:1 撑满剩余空间、
  // shrink:1 配 ellipsis 收超长文案。短文案（如「一切正常」）观感不受影响。
  assert.match(
    block,
    /flex:\s*1 1 0;/,
    'IR-H-02（r1）：flex-basis 必须是 0，否则长文案会在换行判断阶段把图标和文案拆成两行',
  );
  assert.doesNotMatch(
    block,
    /flex:\s*1 1 auto/,
    'flex-basis 不得是 auto——那正是图标和文案被拆到两行的成因（IR-H-02 验收打回）',
  );
  assert.match(block, /min-width:\s*0/, 'IR-H-02：min-width 必须能降到 0，否则 shrink 无效');
  assert.match(block, /overflow:\s*hidden/, 'IR-H-02：缺 overflow:hidden，ellipsis 生效不了');
  assert.match(block, /text-overflow:\s*ellipsis/, 'IR-H-02：缺 text-overflow:ellipsis');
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
