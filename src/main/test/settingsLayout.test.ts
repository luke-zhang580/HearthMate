/**
 * 设置页布局锁（源码锁；渲染层进不了 .test-dist，Electron 在 CI 里起不来）。
 *
 * 两个真机反馈过的「糊成一团」，根子是同一件事：**设置行复用了悬浮层的类名，
 * 被那边的声明压过，而压过之后没人把差异还回来**。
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

const ROOT = path.resolve(__dirname, '../../..');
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

test('设置行的高度由内容决定 —— 别被悬浮层那条定高的 .row 钉住', () => {
  const tokens = read('src/renderer/styles/tokens.css');
  // 行高下限单源：main.css 要用同一个变量把 .row 的定高顶回去
  const rowAt = tokens.indexOf('.setting-row {');
  assert.ok(rowAt > 0, 'tokens.css 缺 .setting-row');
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
  const tokens = read('src/renderer/styles/tokens.css');
  const at = tokens.indexOf('.is-sticky {');
  assert.ok(at > 0, 'tokens.css 缺 .is-sticky');
  const block = tokens.slice(at, tokens.indexOf('}', at));
  for (const decl of ['position: sticky', 'top: 72px', 'align-self: start'])
    assert.ok(block.includes(decl), `.is-sticky 缺 ${decl}`);

  // .settings-nav 曾经把这三条抄了一份（却没挂类名），窄屏取消规则因此扫不到它
  const navAt = tokens.indexOf('.settings-nav {');
  assert.ok(navAt > 0, 'tokens.css 缺 .settings-nav');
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
