/**
 * 宿主样式表的极简层叠求值（R5-X1 / IR-H2-02-r2）。
 *
 * happy-dom 不加载 `<link>` 样式表、也不做布局，所以「表头 sticky 相对谁计算」「卡名底片挂没挂上」
 * 这类层叠问题，DOM 用例一直只能退回源码锁（锁声明长什么样），把缺陷锁成规格的事出过不止一次
 * （IR-E2-08）。这里补一层可控的近似：按宿主 HTML 的 `<link>` 顺序读样式表，平铺出规则
 * （`@container` 按给定的 `#content` 内联尺寸求值，`@media` / `@supports` 一律不参与——forced-colors、
 * 深浅色偏好之类条件样式不属于常规层叠），用 happy-dom 的 `Element.matches()` 判命中，按
 * 「!important → 特异性 → 源码顺序」取胜出值；自定义属性沿祖先链继承（行内样式优先）并展开 `var()`。
 *
 * 刻意不做的：计算值换算（em / % / calc 不求值）、简写属性除 `overflow` 以外都不拆、
 * `@layer` / 级联层、`:hover` 这类状态伪类（happy-dom 一律判不中，正好当「常态」看）。
 * 用它的用例只断言「谁赢了 / 解析成什么字面值」，不要拿它量尺寸——尺寸请进 scripts/cascade-smoke。
 *
 * NEW-overlay-03（测试基建，2026-09-28）：`safeMatches()` 每次都先清本元素自己的 `matches()`
 * 缓存（`el[PropertySymbol.clearCache]()`）再问 happy-dom，不依赖它的缓存失效——原因见下。
 *
 * happy-dom 20.14.5 的 `Element.matches(selector)` 按 `(元素, 选择器字符串)` 缓存结果
 * （`query-selector/QuerySelector.ts` 的 `element[PropertySymbol.cache].matches`），只有
 * `Node[PropertySymbol.clearCache]()` 清过的那份才会失效；这个方法只在**该元素自己**发生结构变动
 * （`appendChild` / `removeChild` 等）或属性变动时由 `reportMutation` 触发，且只清「登记在这个
 * 元素自己身上」的缓存项。对形如 `html[data-locked='false'] .unlock-badge` 这类跨层级的选择器，
 * `matchSelector()` 在按 descendant 组合符向上找祖先时，只把 cachedItem 登记到**直接父元素**的
 * `affectsCache`（`QuerySelector.ts:500-503`），继续往上爬到 `<html>` 才匹配成功的那一步
 * （`selectorItems.length === 1` 直接返回）完全不登记——所以改 `<html data-locked>` 之后，
 * 后代元素上关于这条选择器的缓存不会失效，同一份文档里先查一次再改祖先属性复查，读到的是陈旧结果：
 * 可能是假红（该命中的没命中），也可能是假绿（不该命中的仍命中，此前一直隐藏没暴露的方向）。
 * fix7-overlay 在 IR2-F-10/F-23 上踩过假红，当时绕开的办法是把锁定态另起一份全新文档来测
 * （`overlayR7Units.test.ts`），而不是修缓存本身——那份文档没有陈旧缓存，但调用方得记得「不能在
 * 同一份文档里翻转祖先状态复查」，这条限制没写进这个 fixture 的接口，容易被下一个用例踩到。
 *
 * 这里直接把限制拆掉：`el[PropertySymbol.clearCache]()` 是 happy-dom 从 `happy-dom` 包根导出的
 * 公开符号（`PropertySymbol.clearCache`，`nodes/node/Node.ts` 的 `public` 方法），在
 * `el.matches(selector)` 之前调用会清空这个元素自己的 `cache.matches`（连带清掉登记在它身上的
 * `affectsCache` 项），迫使 happy-dom 对这一次调用重新走真实匹配、读取祖先链的当前属性——不再有
 * 任何缓存能陈旧。调用方因此不再需要「另起文档」这种规避手法（继续这样写也不受影响，只是不再必须）。
 * 代价是放弃了 happy-dom 这层缓存带来的性能收益，但这个 fixture 本来就只断言层叠胜出值、不用来
 * 量尺寸（见上），量级可接受。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { PropertySymbol } from 'happy-dom';
import type { Element } from 'happy-dom';

/** `.test-dist/test/fixtures` → 仓库根 */
const REPO_ROOT = path.resolve(__dirname, '../../..');

type Specificity = readonly [number, number, number];

/** 规则的生效条件：null = 常规；container = `@container (min/max-width)`；other = 不参与求值 */
type RuleCond = null | { readonly min?: number; readonly max?: number } | 'other';

interface Decl {
  readonly prop: string;
  readonly value: string;
  readonly important: boolean;
}

export interface CssRule {
  /** 单个复合选择器（逗号已拆开、空白已压平） */
  readonly selector: string;
  readonly spec: Specificity;
  /** 跨样式表的全局源码顺序（同一条规则拆出的选择器共用一个序号） */
  readonly order: number;
  readonly decls: readonly Decl[];
  readonly cond: RuleCond;
  /** 出处（`styles/xxx.css`），报错信息用 */
  readonly sheet: string;
}

/**
 * 宿主页（相对仓库根）。r15 起主窗只有 WASM 页 `crates/hm-ui/index.html`：首帧骨架静态挂着主窗三张表
 * （`./styles/…`，trunk 把 `src/renderer/styles` 原样拷到产物 `styles/`，同序同名）。TS 悬浮层页 `overlay.html`
 * 随 r15-del-ovl-ts 删除（悬浮层由 hm-ui 出货，层叠类用例归 D2），传 `'overlay'` 编译期即红。
 */
const HOST_PAGES = {
  index: 'crates/hm-ui/index.html',
} as const;

/** 宿主页按 `<link rel="stylesheet">` 顺序加载的样式表（相对仓库根，落到 `src/renderer/styles/` 源文件） */
export function hostSheets(host: 'index'): string[] {
  const html = fs.readFileSync(path.join(REPO_ROOT, HOST_PAGES[host]), 'utf8');
  const hrefs = [...html.matchAll(/<link rel="stylesheet" href="\.\/(styles\/[\w-]+\.css)"/g)].map(
    (m) => `src/renderer/${m[1]!}`,
  );
  if (hrefs.length < 3) throw new Error(`${host}.html 只找到 ${hrefs.length} 张样式表，扫描不作数`);
  return hrefs;
}

/** 下标 open 处的 `{`（或 `(`）对应的闭合位置 */
function matchClose(src: string, open: number, a = '{', b = '}'): number {
  let depth = 0;
  for (let i = open; i < src.length; i += 1) {
    if (src[i] === a) depth += 1;
    else if (src[i] === b) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return src.length;
}

/** 顶层逗号拆分（括号里的逗号不算：`:is(a, b)`、`:not(.x, .y)`） */
export function splitTopLevel(list: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < list.length; i += 1) {
    const ch = list[i];
    if (ch === '(') depth += 1;
    else if (ch === ')') depth -= 1;
    else if (ch === ',' && depth === 0) {
      out.push(list.slice(start, i));
      start = i + 1;
    }
  }
  out.push(list.slice(start));
  return out.map((s) => s.trim().replace(/\s+/g, ' ')).filter(Boolean);
}

function skipIdent(s: string, i: number): number {
  let j = i;
  while (j < s.length && /[\w-]/.test(s[j]!)) j += 1;
  return j;
}

const LEGACY_PSEUDO_ELEMENTS = new Set(['before', 'after', 'first-line', 'first-letter']);

/** 选择器特异性 [id, class/属性/伪类, 类型/伪元素]（Selectors 4：:is/:not/:has 取参数最大值，:where 记 0） */
export function specificity(selector: string): Specificity {
  let a = 0;
  let b = 0;
  let c = 0;
  const s = selector;
  let i = 0;
  while (i < s.length) {
    const ch = s[i]!;
    if (ch === '#') {
      a += 1;
      i = skipIdent(s, i + 1);
    } else if (ch === '.') {
      b += 1;
      i = skipIdent(s, i + 1);
    } else if (ch === '[') {
      b += 1;
      const close = s.indexOf(']', i);
      i = close < 0 ? s.length : close + 1;
    } else if (ch === ':') {
      if (s[i + 1] === ':') {
        c += 1;
        i = skipIdent(s, i + 2);
        if (s[i] === '(') i = matchClose(s, i, '(', ')') + 1;
        continue;
      }
      const end = skipIdent(s, i + 1);
      const name = s.slice(i + 1, end).toLowerCase();
      if (s[end] === '(') {
        const close = matchClose(s, end, '(', ')');
        const arg = s.slice(end + 1, close);
        if (name === 'is' || name === 'not' || name === 'has' || name === 'matches') {
          let best: Specificity = [0, 0, 0];
          for (const part of splitTopLevel(arg)) {
            const sp = specificity(part);
            if (compareSpec(sp, best) > 0) best = sp;
          }
          a += best[0];
          b += best[1];
          c += best[2];
        } else if (name !== 'where') {
          b += 1;
        }
        i = close + 1;
      } else {
        if (LEGACY_PSEUDO_ELEMENTS.has(name)) c += 1;
        else b += 1;
        i = end;
      }
    } else if (/[a-zA-Z]/.test(ch)) {
      c += 1;
      i = skipIdent(s, i);
    } else {
      i += 1; // 组合符 / 空白 / *
    }
  }
  return [a, b, c];
}

function compareSpec(x: Specificity, y: Specificity): number {
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

/** `@container` 前导里的 min/max-width（px）；带名字、style()、别的特性一律当 other */
function containerCond(prelude: string): RuleCond {
  const body = prelude.replace(/^@container\s*/, '').trim();
  const stripped = body
    .replace(/\((?:min|max)-width:\s*\d+px\)/g, '')
    .replace(/\band\b/g, '')
    .trim();
  if (stripped) return 'other';
  const min = /\(min-width:\s*(\d+)px\)/.exec(body);
  const max = /\(max-width:\s*(\d+)px\)/.exec(body);
  return {
    ...(min ? { min: Number(min[1]) } : {}),
    ...(max ? { max: Number(max[1]) } : {}),
  };
}

function combine(outer: RuleCond, inner: RuleCond): RuleCond {
  if (outer === 'other' || inner === 'other') return 'other';
  if (!outer) return inner;
  if (!inner) return outer;
  const min = Math.max(outer.min ?? 0, inner.min ?? 0);
  const max = Math.min(outer.max ?? Infinity, inner.max ?? Infinity);
  return {
    ...(min > 0 ? { min } : {}),
    ...(Number.isFinite(max) ? { max } : {}),
  };
}

function parseDecls(body: string): Decl[] {
  const out: Decl[] = [];
  let depth = 0;
  let start = 0;
  const parts: string[] = [];
  for (let i = 0; i < body.length; i += 1) {
    const ch = body[i];
    if (ch === '(') depth += 1;
    else if (ch === ')') depth -= 1;
    else if (ch === ';' && depth === 0) {
      parts.push(body.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(body.slice(start));
  for (const raw of parts) {
    const colon = raw.indexOf(':');
    if (colon < 0) continue;
    const prop = raw.slice(0, colon).trim();
    if (!prop) continue;
    let value = raw
      .slice(colon + 1)
      .trim()
      .replace(/\s+/g, ' ');
    const important = /!\s*important$/i.test(value);
    if (important) value = value.replace(/\s*!\s*important$/i, '').trim();
    if (prop === 'overflow') {
      // 简写：一个值 = 两轴同值；两个值 = x y
      const [x, y = x] = value.split(' ');
      out.push({ prop: 'overflow-x', value: x!, important });
      out.push({ prop: 'overflow-y', value: y!, important });
      continue;
    }
    out.push({ prop, value, important });
  }
  return out;
}

function parseBlock(
  src: string,
  cond: RuleCond,
  sheet: string,
  out: CssRule[],
  seq: { n: number },
): void {
  let i = 0;
  while (i < src.length) {
    const open = src.indexOf('{', i);
    if (open < 0) break;
    let prelude = src.slice(i, open);
    // `@import …;` 这类语句式 at 规则没有块：取最后一个分号之后的部分作前导
    prelude = prelude.slice(prelude.lastIndexOf(';') + 1).trim();
    const close = matchClose(src, open);
    const inner = src.slice(open + 1, close);
    if (prelude.startsWith('@')) {
      if (/^@container\b/.test(prelude))
        parseBlock(inner, combine(cond, containerCond(prelude)), sheet, out, seq);
      else if (/^@(?:media|supports|layer|scope)\b/.test(prelude))
        parseBlock(inner, 'other', sheet, out, seq);
      // @keyframes / @font-face / @property …：不是元素规则
    } else if (prelude) {
      const decls = parseDecls(inner);
      const order = seq.n;
      seq.n += 1;
      for (const selector of splitTopLevel(prelude))
        out.push({ selector, spec: specificity(selector), order, decls, cond, sheet });
    }
    i = close + 1;
  }
}

/** 按加载顺序平铺整组样式表的规则（含条件规则，求值时再按宽度筛） */
export function loadRules(files: readonly string[]): CssRule[] {
  const out: CssRule[] = [];
  const seq = { n: 0 };
  for (const rel of files) {
    const src = fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    parseBlock(src, null, rel.replace(/^src\/renderer\//, ''), out, seq);
  }
  if (out.length < 200) throw new Error(`只平铺出 ${out.length} 条规则，扫描不作数`);
  return out;
}

/** 求值环境：`#content` 的内联尺寸（驱动 `@container`） */
export interface CascadeEnv {
  readonly rules: readonly CssRule[];
  readonly containerWidth: number;
}

function condHolds(cond: RuleCond, width: number): boolean {
  if (cond === null) return true;
  if (cond === 'other') return false;
  return (
    (cond.min === undefined || width >= cond.min) && (cond.max === undefined || width <= cond.max)
  );
}

function safeMatches(el: Element, selector: string): boolean {
  if (selector.includes('::')) return false; // 伪元素规则落在伪元素上，不是这个元素
  // NEW-overlay-03：先清本元素自己的 matches() 缓存再问，不依赖 happy-dom 的缓存失效——
  // 祖先属性翻转不会让这条缓存失效（文件头注释有完整机制说明），每次强制重新求值就不会读到陈旧结果。
  // `PropertySymbol.clearCache` 是 happy-dom 从包根导出的公开符号，`Node` 上是 `public` 方法
  // （见文件头注释）；用一个只声明这一个计算键的桥接类型去转型，避免依赖 `Element` 类型定义本身
  // 是否结构化暴露了这个符号成员。
  (el as unknown as Record<typeof PropertySymbol.clearCache, () => void>)[
    PropertySymbol.clearCache
  ]();
  try {
    return el.matches(selector);
  } catch {
    return false; // happy-dom 不认的选择器：当作命不中
  }
}

export interface Winner {
  readonly value: string;
  readonly rule: CssRule;
}

/** 元素上某属性的层叠胜出声明（不含继承、不含行内样式）；没有任何规则声明则 undefined */
export function winning(el: Element, prop: string, env: CascadeEnv): Winner | undefined {
  let best: { decl: Decl; rule: CssRule } | undefined;
  for (const rule of env.rules) {
    if (!condHolds(rule.cond, env.containerWidth)) continue;
    let decl: Decl | undefined;
    for (const d of rule.decls) {
      if (d.prop !== prop) continue;
      // 同一规则体里：!important 压过普通声明，同档后写的胜出
      if (!decl || d.important || !decl.important) decl = d;
    }
    if (!decl || !safeMatches(el, rule.selector)) continue;
    if (best) {
      const byImportant = Number(decl.important) - Number(best.decl.important);
      const bySpec = compareSpec(rule.spec, best.rule.spec);
      const later = rule.order >= best.rule.order;
      if (byImportant < 0 || (byImportant === 0 && (bySpec < 0 || (bySpec === 0 && !later))))
        continue;
    }
    best = { decl, rule };
  }
  return best ? { value: best.decl.value, rule: best.rule } : undefined;
}

function inlineValue(el: Element, prop: string): string {
  const style = (el as unknown as { style?: { getPropertyValue(n: string): string } }).style;
  return style ? style.getPropertyValue(prop).trim() : '';
}

/** 自定义属性：沿祖先链找第一个声明（行内样式优先于样式表），找不到为 undefined */
export function customProperty(el: Element, name: string, env: CascadeEnv): string | undefined {
  for (let cur: Element | null = el; cur; cur = cur.parentElement) {
    const inline = inlineValue(cur, name);
    if (inline) return inline;
    const w = winning(cur, name, env);
    if (w) return w.value;
  }
  return undefined;
}

/** 在元素 el 的上下文里展开 value 中的全部 `var(--x[, 回退])` */
export function resolveVars(el: Element, value: string, env: CascadeEnv, depth = 0): string {
  if (depth > 12) throw new Error(`var() 链过深：${value}`);
  const at = value.indexOf('var(');
  if (at < 0) return value;
  const open = at + 3;
  const close = matchClose(value, open, '(', ')');
  const inner = value.slice(open + 1, close);
  const comma = splitTopLevel(inner);
  const name = comma[0]!.trim();
  const fallback = inner.includes(',') ? inner.slice(inner.indexOf(',') + 1).trim() : undefined;
  const found = customProperty(el, name, env);
  const replacement =
    found !== undefined
      ? resolveVars(el, found, env, depth + 1)
      : fallback !== undefined
        ? resolveVars(el, fallback, env, depth + 1)
        : '';
  return resolveVars(el, value.slice(0, at) + replacement + value.slice(close + 1), env, depth + 1);
}

/** 普通属性的使用值字面量：层叠胜出值（行内样式优先）展开 var() 后返回；无声明为 undefined */
export function usedValue(el: Element, prop: string, env: CascadeEnv): string | undefined {
  const inline = inlineValue(el, prop);
  if (inline) return resolveVars(el, inline, env);
  const w = winning(el, prop, env);
  return w ? resolveVars(el, w.value, env) : undefined;
}

/** 可继承属性（color 之类）：自身没有声明就沿祖先链取，var() 在声明所在的元素上展开 */
export function inheritedValue(el: Element, prop: string, env: CascadeEnv): string | undefined {
  for (let cur: Element | null = el; cur; cur = cur.parentElement) {
    const v = usedValue(cur, prop, env);
    if (v !== undefined) return v;
  }
  return undefined;
}

/**
 * 元素是不是滚动容器（CSS Overflow 3 §3）：两轴使用值里有一个不是 visible / clip 即是；
 * 一轴写了非 visible 值时另一轴的 visible 会被换算成 auto——所以 `overflow-x:auto; overflow-y:hidden`
 * 与 `overflow-x:auto` 单写一样都是滚动容器，只有 visible / clip 不是。
 */
export function isScrollContainer(el: Element, env: CascadeEnv): boolean {
  const x = usedValue(el, 'overflow-x', env) ?? 'visible';
  const y = usedValue(el, 'overflow-y', env) ?? 'visible';
  const passive = (v: string): boolean => v === 'visible' || v === 'clip';
  return !passive(x) || !passive(y);
}

/** 报错用：`tag#id.class1.class2` */
export function describe(el: Element): string {
  const id = el.id ? `#${el.id}` : '';
  const cls = [...el.classList].map((c) => `.${c}`).join('');
  return `${el.tagName.toLowerCase()}${id}${cls}`;
}
