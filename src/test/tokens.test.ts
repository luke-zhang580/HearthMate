/**
 * 设计令牌的回归锁（FINAL-SPEC v1.1 §9.1「第 0 步 · 基线」的测试项）。
 *
 * 这一套全是**源码锁**：渲染层 CSS 进不了 .test-dist，Electron 也起不来，所以只能断言
 * 「那条声明确实按令牌化后的形态存在 / 那个旧字面确实不存在了」。
 *
 * 规范特别点名的失效模式（§9.1 末句、§11-5）：
 *   · grep 型断言**零匹配时会静默全绿** —— 所以每一条扫描都先断言「扫描面本身非空」
 *     （文件读到了、选择器块找得到、命中数 > 0），再断言内容；
 *   · `--hm-surface-rgb` 化只要漏改一处，面板拉到 0.4 透明度时就会露出一块不透明的底。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  // 零匹配守卫的第一层：文件本身必须读到了像样的内容
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

const TOKENS = 'src/renderer/styles/tokens.css';
/** 原 tokens.css F / G 段：2026-09-19 拆出，两个宿主各自只加载自己那份 */
const COMP_OVERLAY = 'src/renderer/styles/components-overlay.css';
const MAIN = 'src/renderer/styles/main.css';
const OVERLAY = 'src/renderer/styles/overlay.css';

/** 取一条规则的声明体（不含大括号）；找不到就让测试失败，而不是返回空串静默通过 */
function ruleBody(css: string, selector: string, label: string): string {
  const start = css.indexOf(selector);
  assert.ok(start >= 0, `${label}：找不到规则 ${selector}`);
  const open = css.indexOf('{', start);
  const close = css.indexOf('}', open);
  assert.ok(open > 0 && close > open, `${label}：${selector} 规则体不完整`);
  return css.slice(open + 1, close);
}

/* ───────────────────────── tokens.css 结构 ───────────────────────── */

test('tokens.css：令牌段齐全（组件层已拆出），--hm-* 原语与旧名派生都在', () => {
  const css = read(TOKENS);
  // F / G 段已搬进 components-main.css / components-overlay.css，tokens.css 只剩两窗共用的部分
  for (const marker of ['A 段', "A'段", 'B 段', 'C 段', 'D 段', 'E 段', 'H 段'])
    assert.ok(css.includes(marker), `缺 ${marker}`);
  for (const marker of ['F 段', 'G 段'])
    assert.ok(!css.includes(`   ${marker} · `), `${marker} 应已移出 tokens.css`);
  // 原语抽查（§2.1.1–2.1.4 每张表各取几个）
  for (const token of [
    '--hm-base:',
    '--hm-base-sidebar:',
    '--hm-base-elevated:',
    '--hm-surface-rgb:',
    '--hm-row-rgb:',
    '--hm-surface-1:',
    '--hm-surface-3:',
    '--hm-line:',
    '--hm-line-strong:',
    '--hm-text:',
    '--hm-text-2:',
    '--hm-text-3:',
    '--hm-accent:',
    '--hm-ok:',
    '--hm-warn:',
    '--hm-err:',
    '--hm-sample:',
    '--hm-unknown:',
    '--hm-radius-xs:',
    '--hm-radius-sm:',
    '--hm-radius-md:',
    '--hm-radius-lg:',
    '--hm-radius-panel:',
    '--hm-shadow-1:',
    '--hm-shadow-2:',
    '--hm-shadow-pop:',
    '--hm-motion-fast:',
    '--hm-motion-base:',
    '--hm-motion-enter:',
  ])
    assert.ok(css.includes(token), `tokens.css 缺原语 ${token}`);
  // C 段已清空（§2.1「文件与加载」；最后 13 个旧名 2026-09-23 D1-15 迁移后删除）
  for (const legacy of RETIRED_LEGACY)
    assert.ok(!stripComments(css).includes(`${legacy}:`), `tokens.css 又声明了旧名 ${legacy}`);
});

test('tokens.css：8px 档是 --hm-radius-md（旧名 --radius-sm 已退役），.btn 用 --hm-radius-sm（6）', () => {
  const css = read(TOKENS);
  // §0.1 #2 / §0.2 #1：旧名 --radius-sm 曾指向 8px 那一档（--hm-radius-md）；2026-09-23 D1-15 引用全部
  // 迁成 --hm-radius-md 后别名删除，6 / 8 错位不再可能发生
  assert.doesNotMatch(css, /--radius-sm:/);
  assert.match(css, /--hm-radius-md:\s*8px/);
  assert.match(css, /--hm-radius-sm:\s*6px/);
  // §8 按钮：border-radius 必须是 --hm-radius-sm，不能误用旧名（过渡期最高风险的 6/8 错位）
  const btn = ruleBody(read(TOKENS), '.btn {', TOKENS);
  assert.match(btn, /border-radius:\s*var\(--hm-radius-sm\)/);
  assert.doesNotMatch(btn, /border-radius:\s*var\(--radius-sm\)/);
});

test('tokens.css：--hm-glass 的下限是字面 .4，不许变量化（§0.1 #3 / §3.9 硬约束）', () => {
  for (const rel of [TOKENS, OVERLAY]) {
    const css = read(rel);
    const line = css.split('\n').find((l) => l.includes('--hm-glass:'));
    assert.ok(line, `${rel} 缺 --hm-glass 声明`);
    assert.match(
      line,
      /max\(var\(--panel-alpha[^)]*\),\s*0?\.4\)/,
      `${rel} 的 --hm-glass 下限必须是字面 .4（不能写成 var(--hm-glass-min)）`,
    );
  }
});

test('tokens.css：行底随 --panel-alpha 联动（§0.1 #4，终结「拉到 0.4 只有缝隙透出」）', () => {
  // prettier 会把长声明折行，断言前先把空白压平：这里查的是「联动公式在不在」，不是排版
  const css = read(TOKENS).replace(/\s+/g, ' ');
  assert.match(css, /--hm-row-bg: rgba\( ?var\(--hm-row-rgb\) \/ calc\(/);
  assert.match(css, /--hm-row-bg-hover: rgba\( ?var\(--hm-row-rgb\) \/ calc\(/);
  // 公式必须真的引用 --panel-alpha，否则「拉到 0.4 只有缝隙透出」会原样复发
  assert.match(css, /--hm-row-bg: rgba\([^;]*var\(--panel-alpha/);
});

/* ───────────────────────── 旧字面清零 ───────────────────────── */

/** §9.1 点名的旧字面：任何一处残留都会在换肤 / 0.4 透明度下露馅 */
const DEAD_LITERALS = [
  '#23242b',
  '#16161a',
  '#1c1c22',
  'rgba(28,28,30',
  'rgba(10,132,255',
  '#8cc4ff',
  '#9cc7ff',
  '#7ab8ff',
  'rgba(8,10,16',
] as const;

test('两份 CSS 都不再含 §9.1 点名的旧字面（漏一处，0.4 透明度就露出不透明块）', () => {
  assert.ok(DEAD_LITERALS.length === 9, '旧字面清单被改动过，请同步规范 §9.1');
  for (const rel of [MAIN, OVERLAY]) {
    const css = read(rel).toLowerCase();
    for (const lit of DEAD_LITERALS) {
      // 逐条定位到行号，失败时直接告诉人改哪一行
      const lines = css
        .split('\n')
        .map((l, i) => [i + 1, l] as const)
        .filter(([, l]) => l.includes(lit.toLowerCase()))
        .map(([n]) => n);
      assert.deepEqual(lines, [], `${rel} 仍含旧字面 ${lit}（行 ${lines.join(', ')}）`);
    }
  }
});

test('悬浮层两份 CSS：字号一律 em + 兜底公式，不再有裸 px 字号（§2.2）', () => {
  const css = read(OVERLAY) + '\n' + read(COMP_OVERLAY);
  const bare = css
    .split('\n')
    .map((l, i) => [i + 1, l] as const)
    // 兜底公式里的 9px 在 calc() 内，是分母补偿，不算裸字号
    .filter(([, l]) => /font-size:\s*[0-9.]+px/.test(l) && !l.includes('calc('))
    .map(([n, l]) => `${n}: ${l.trim()}`);
  assert.deepEqual(bare, [], `悬浮层 CSS 仍有裸 px 字号：\n${bare.join('\n')}`);
});

test('overlay.css：兜底公式确实用上了（0.7 缩放下不得低于 9px）', () => {
  const css = read(OVERLAY);
  const hits = css.match(/max\(var\(--fs[^)]*\),\s*calc\(9px\s*\/\s*var\(--overlay-scale/g) ?? [];
  // 零匹配守卫：规范 §2.2 列了 13 个类要用这条公式，少于 8 处说明根本没落实
  assert.ok(hits.length >= 8, `兜底公式只出现 ${hits.length} 处，§2.2 要求覆盖 13 个类`);
});

/* ───────────────────────── 两个宿主都挂上了 tokens.css ───────────────────────── */

// r15：TS 主窗页 src/renderer/index.html 已删，主窗一侧改锁出货的 WASM 主窗页 crates/hm-ui/index.html
// （首帧骨架静态挂同样三张表、同序同路径，r13 w3-parity-fix P2-1）
test('两个宿主页各自按 tokens → 组件层 → 自有样式的顺序加载，且不串宿主', () => {
  for (const [rel, comp, own, foreign] of [
    [
      'crates/hm-ui/index.html',
      'styles/components-main.css',
      'styles/main.css',
      'components-overlay',
    ],
    [
      'src/renderer/overlay.html',
      'styles/components-overlay.css',
      'styles/overlay.css',
      'components-main',
    ],
  ] as const) {
    const html = read(rel);
    const tokensAt = html.indexOf('styles/tokens.css');
    const compAt = html.indexOf(comp);
    const ownAt = html.indexOf(own);
    assert.ok(tokensAt > 0, `${rel} 没引入 tokens.css`);
    assert.ok(compAt > 0, `${rel} 没引入 ${comp}`);
    assert.ok(ownAt > 0, `${rel} 没引入 ${own}`);
    // 覆盖链：令牌在最前，组件层居中，宿主自有样式最后（它要能盖住前两者）
    assert.ok(tokensAt < compAt, `${rel} 必须先引 tokens.css 再引 ${comp}`);
    assert.ok(compAt < ownAt, `${rel} 必须先引 ${comp} 再引 ${own}`);
    // 拆分的全部收益在这一条：别的宿主那份组件层不该被加载
    assert.ok(!html.includes(foreign), `${rel} 不该加载 ${foreign}`);
  }
  // A' 段的 --hm-surface-rgb: 15 16 22 挂在 html[data-host="overlay"] 上
  assert.match(read('src/renderer/overlay.html'), /<html[^>]*data-host="overlay"/);
  assert.doesNotMatch(read('crates/hm-ui/index.html'), /<html[^>]*data-host=/);
});

test('主窗与悬浮层的 :root 只做旧名派生，不再自带字面值（§2.1「文件与加载」）', () => {
  // 主窗旧名 2026-09-23 全部迁走（D1-15），main.css 不再有 :root
  assert.ok(!stripComments(read(MAIN)).includes(':root {'), 'main.css 又长出了 :root 旧名块');
  for (const rel of [OVERLAY]) {
    const css = read(rel);
    const body = ruleBody(css, ':root {', rel);
    const decls = body
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l.startsWith('--'));
    // 零匹配守卫：悬浮层的旧名兼容面 2026-09-19 整体删除，:root 只剩 --hm-glass 一条；
    // 主窗仍留着在用的旧名派生。两边各按自己的下限校验，不用同一个数字糊过去。
    if (rel === OVERLAY) {
      assert.deepEqual(
        decls.map((d) => d.split(':')[0]?.trim()),
        ['--hm-glass'],
        'overlay.css 的 :root 只该剩 --hm-glass，别再往回加旧名别名',
      );
    }
    for (const decl of decls) {
      const ok =
        decl.includes('var(--hm-') ||
        // 允许保留的例外：玻璃底下限（字面 .4 是硬约束）、职业色缺省、压层常量、面板圆角
        /--hm-glass:|--klass|--z-|--hm-radius-panel:|--hm-glass-top:/.test(decl);
      assert.ok(ok, `${rel} 的 :root 仍有字面值：${decl}`);
    }
  }
});

/* ─────────────────── 旧名别名清除（2026-09-19 用户裁决） ─────────────────── */

/**
 * C 段最后 13 个旧名（2026-09-23 D1-15 迁移到 --hm-* 后删除）。渲染层（CSS / HTML / TS）
 * 不得再声明或引用；设计稿副本（docs/ui-design）不在此列，它是历史画板。
 */
const RETIRED_LEGACY = [
  '--bg-2',
  '--border-strong',
  '--surface',
  '--surface-hover',
  '--border',
  '--text',
  '--text-dim',
  '--text-faint',
  '--muted',
  '--accent',
  '--green',
  '--radius',
  '--radius-sm',
] as const;

/**
 * 被删的 30 个死变量（零 `var()` 引用）。名单与 UI-DESIGN-SPEC §2.1「文件与加载」同源。
 * 「旧名是一等公民、永久保留」的口径到此为止：任何一个名字重新出现（声明或引用）
 * 都要在这里被挡下，否则运行期又会多出一堆没人读的孤儿变量。
 */
const DELETED_VARS = [
  // 主窗旧名
  '--bg',
  '--bg-sidebar',
  '--bg-input',
  '--surface-solid',
  '--surface-active',
  '--font',
  '--accent-hover',
  '--orange',
  '--danger',
  '--shadow',
  '--ease',
  // 悬浮层旧名
  '--hm-label',
  '--hm-secondary',
  '--hm-tertiary',
  '--hm-hairline',
  '--hm-divider',
  '--hm-fill',
  '--hm-fill-hover',
  '--hm-green',
  '--hm-orange',
  '--hm-yellow',
  '--hm-red',
  '--hm-purple',
  '--hm-teal',
  '--hm-pink',
  '--hm-radius',
  '--hm-shadow',
  '--hm-inset',
  '--hm-ease',
  // 组件局部（非旧名）：色点已废，值色走 --tone-text
  '--tone',
  // 2026-09-22 UI-08：最后一处引用 td.loss 改走 --hm-err-text（--hm-err 作字不达 AA），随之删除
  '--red',
  // 间距阶 --hm-sp-1..7：产品 CSS 从未引用，间距一律写字面值
  '--hm-sp-1',
  '--hm-sp-2',
  '--hm-sp-3',
  '--hm-sp-4',
  '--hm-sp-5',
  '--hm-sp-6',
  '--hm-sp-7',
] as const;

/** 注释里点名「删了哪些」是合法的文档行为，扫描只看真声明 / 真引用 */
function stripComments(text: string): string {
  return text.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(/<!--[\s\S]*?-->/g, ' ');
}

/**
 * 旧 ts-rs 对照件目录（C3-14 前写在源码树、.gitignore 遮住）：本机残留不入库、CI 上不存在，
 * 扫进来会让本机与 CI 两个结论（IR-G-13）。D-1 的生成物在 src/shared/contract，照常扫。
 */
const STALE_GENERATED_DIR = 'src/shared/generated';
/** Rust 生成的展示口径对拍向量（C1-11）：纯数据，不产出 class */
const CONTRACT_VECTORS_FILE = 'src/shared/contract/vectors.ts';

function walkTs(dir: string, out: string[]): string[] {
  for (const entry of fs.readdirSync(path.join(ROOT, dir), { withFileTypes: true })) {
    const rel = `${dir}/${entry.name}`;
    if (entry.isDirectory() && rel === STALE_GENERATED_DIR) continue;
    if (entry.isDirectory()) walkTs(rel, out);
    else if (entry.name.endsWith('.ts')) out.push(rel);
  }
  return out;
}

test('被删的 38 个变量名不再出现在任何 CSS / HTML / TS 里（注释除外）', () => {
  // 30 个是 src/renderer/styles 实测的零 var() 引用声明，7 个是只活在设计系统副本里的间距阶，
  // 1 个（--red）是 2026-09-22 最后一处引用改掉后跟着删的
  assert.equal(DELETED_VARS.length, 38, '被删名单被改动过，请同步规范 §2.1');
  const files = [
    TOKENS,
    MAIN,
    OVERLAY,
    COMP_OVERLAY,
    'src/renderer/styles/components-main.css',
    'src/renderer/overlay.html',
    'docs/ui-design/tokens.css',
    ...fs
      .readdirSync(path.join(ROOT, 'docs/ui-design/prototype/boards'))
      .filter((f) => f.endsWith('.html'))
      .map((f) => `docs/ui-design/prototype/boards/${f}`),
    ...walkTs('src/renderer/src', []),
    ...walkTs('src/shared', []),
  ];
  // 零匹配守卫：扫描面必须像样，且扫描器要能在同一批文件里真的命中「仍在用」的名字
  assert.ok(files.length > 60, `扫描面只有 ${files.length} 个文件，扫描不作数`);
  const texts = files.map(
    (rel) => [rel, stripComments(fs.readFileSync(path.join(ROOT, rel), 'utf8'))] as const,
  );
  for (const live of ['--hm-surface-1', '--hm-radius-md', '--hm-glass'])
    assert.ok(
      texts.some(([, t]) => new RegExp(`${live}(?![\\w-])`).test(t)),
      `扫描器连在用的 ${live} 都找不到，说明扫描逻辑坏了`,
    );
  const hits: string[] = [];
  for (const name of DELETED_VARS) {
    const re = new RegExp(`${name}(?![\\w-])`);
    for (const [rel, text] of texts) {
      const line = text.split('\n').findIndex((l) => re.test(l));
      if (line >= 0) hits.push(`${rel}:${line + 1} ${name}`);
    }
  }
  assert.deepEqual(hits, [], `被删的变量名又出现了：\n${hits.join('\n')}`);
});

/* ───────────────────────── 窗口底色 ───────────────────────── */

test('窗口底色与 --hm-base 同值（消首屏闪色，§5.1 / §9.1）', () => {
  // Electron 时代这条锁的是 BrowserWindow 的两处 backgroundColor；主进程归档到
  // archive/electron-ts 后，窗口底色由 Tauri 的窗口声明给出。
  const conf = read('crates/hm-app/tauri.conf.json');
  const hits = conf.match(/"backgroundColor": "#151517"/g) ?? [];
  assert.ok(hits.length >= 1, `tauri.conf.json 里没有 #151517 的窗口底色，实际 ${hits.length} 处`);
  assert.doesNotMatch(conf, /#131120/, '仍残留旧底色 #131120');
  assert.match(read(TOKENS), /--hm-base:\s*#151517/);
});

/* ───────────────────────── 对比度（数值复核） ───────────────────────── */

/** WCAG 2.x 相对亮度对比度（只收 #rrggbb）；解析失败抛错而不是返回 0 让断言静默通过 */
function wcag(fg: string, bg: string): number {
  const rgb = (hex: string): number[] => {
    const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
    assert.ok(m, `不是 #rrggbb：${hex}`);
    return [0, 2, 4].map((i) => parseInt(m[1]!.slice(i, i + 2), 16));
  };
  const lin = (c: number): number => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const lum = (c: number[]): number =>
    0.2126 * lin(c[0]!) + 0.7152 * lin(c[1]!) + 0.0722 * lin(c[2]!);
  const a = lum(rgb(fg));
  const b = lum(rgb(bg));
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

/** 从一条规则体里取 `--name: #hex` 的值；取不到就失败 */
function tokenHex(body: string, name: string, label: string): string {
  const m = new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})\\b`).exec(body);
  assert.ok(m, `${label} 里找不到 ${name} 的十六进制值`);
  return m[1]!;
}

test('UI-08：primary 实底三档与 err 文字在两种基底上都达 AA 4.5:1', () => {
  const css = read(TOKENS);
  const dark = ruleBody(css, ':root {', 'A 段');
  const light = ruleBody(css, "html[data-base='light'] {", 'B 段');
  const white = tokenHex(dark, '--hm-text-on-accent', 'A 段');
  const rows: [string, string, string, number][] = [];
  for (const [label, body] of [
    ['深', dark],
    ['浅', light],
  ] as const) {
    for (const name of ['--hm-accent-fill', '--hm-accent-fill-hover', '--hm-accent-fill-active'])
      rows.push([label, name, 'on-accent 白字', wcag(white, tokenHex(body, name, label))]);
  }
  // err 文字：主窗底、悬浮层行底（#23242b = --hm-row-rgb 35 36 43）、浅色底
  const errDark = tokenHex(dark, '--hm-err-text', 'A 段');
  rows.push([
    '深',
    '--hm-err-text',
    '--hm-base',
    wcag(errDark, tokenHex(dark, '--hm-base', 'A 段')),
  ]);
  rows.push(['深', '--hm-err-text', '悬浮层行底 #23242b', wcag(errDark, '#23242b')]);
  const errLight = tokenHex(light, '--hm-err-text', 'B 段');
  rows.push([
    '浅',
    '--hm-err-text',
    '--hm-base',
    wcag(errLight, tokenHex(light, '--hm-base', 'B 段')),
  ]);
  const bad = rows
    .filter((r) => r[3] < 4.5)
    .map((r) => `${r[0]} ${r[1]} on ${r[2]}: ${r[3].toFixed(2)}`);
  assert.deepEqual(bad, [], `不达 AA：\n${bad.join('\n')}`);
  // 反证：accent 本身压白字确实不达标（这才需要单独一档 fill）
  assert.ok(wcag(white, tokenHex(dark, '--hm-accent', 'A 段')) < 4.5);
});

test('UI-09：四个薄叠加层令牌深色给白 alpha、浅色给黑 alpha（浅色主题下不再整片消失）', () => {
  const css = read(TOKENS);
  const dark = ruleBody(css, ':root {', 'A 段');
  const light = ruleBody(css, "html[data-base='light'] {", 'B 段');
  const alphaOf = (body: string, name: string, label: string): { rgb: string; a: number } => {
    const m = new RegExp(`${name}:\\s*rgba\\((\\d+), (\\d+), (\\d+), ([\\d.]+)\\)`).exec(body);
    assert.ok(m, `${label} 缺 ${name}（或不是 rgba 字面）`);
    return { rgb: `${m[1]} ${m[2]} ${m[3]}`, a: Number(m[4]) };
  };
  for (const name of ['--hm-scroll-thumb', '--hm-skel', '--hm-grid', '--hm-track']) {
    const d = alphaOf(dark, name, 'A 段');
    const l = alphaOf(light, name, 'B 段');
    assert.equal(d.rgb, '255 255 255', `${name} 深色应是白 alpha`);
    assert.equal(l.rgb, '0 0 0', `${name} 浅色应是黑 alpha`);
    assert.ok(d.a > 0 && d.a < 0.5 && l.a > 0 && l.a < 0.5, `${name} alpha 越界`);
  }
});

test('IR2-E-10：四种稀有度宝石渐变的两端色标对白色费用数字都 ≥4.5:1（两窗共用，不计投影 / 描边）', () => {
  const dark = ruleBody(read(TOKENS), ':root {', 'A 段');
  const gem = ruleBody(read(TOKENS), '.gem {', '.gem');
  // 宝石数字恒白：主窗 / 悬浮层 / 弹层都是这一条（浅色基底也不换字色）
  assert.match(gem, /(?:^|[\s;])color:\s*#fff;/, '.gem 的数字色不再是白色，本用例的前提变了');
  const rows: string[] = [];
  for (const rarity of ['common', 'rare', 'epic', 'legendary']) {
    const m = new RegExp(
      `--hm-gem-${rarity}:\\s*linear-gradient\\(180deg,\\s*(#[0-9a-f]{6}),\\s*(#[0-9a-f]{6})\\)`,
      'i',
    ).exec(dark);
    assert.ok(m, `A 段缺 --hm-gem-${rarity} 两色标渐变`);
    for (const stop of [m[1]!, m[2]!]) {
      const r = wcag('#ffffff', stop);
      if (r < 4.5) rows.push(`--hm-gem-${rarity} 色标 ${stop}: 白字 ${r.toFixed(2)}`);
    }
  }
  assert.deepEqual(rows, [], `宝石白字不达 AA：\n${rows.join('\n')}`);
  // 反证：修前的上段色标确实不达标（传说 #e0a13a 2.25、普通 #8a9099 3.22、稀有 #4a8ee8 3.32）
  for (const old of ['#e0a13a', '#8a9099', '#4a8ee8'])
    assert.ok(wcag('#ffffff', old) < 4.5, `${old} 压白字本应 <4.5`);
});

test('IR2-E-04：依赖未开启的设置行不再整行 opacity，行名 / 数值 / 键值降到三级字（≥4.5，高于压暗行 3:1 下限），说明段不再额外压暗', () => {
  const COMP = 'src/renderer/styles/components-main.css';
  const comp = read(COMP);
  const strip = (s: string): string => s.replace(/\/\*[\s\S]*?\*\//g, '');
  // 压暗规则：选择器组以 `.dep.off {` 收尾（前面是 :has() 的无 JS 兜底）
  const at = comp.indexOf('\n.dep.off {');
  assert.ok(at > 0, `${COMP} 缺 .dep.off 规则`);
  const body = strip(comp.slice(at, comp.indexOf('}', at)));
  assert.match(body, /pointer-events:\s*none/, '依赖行仍要挡住指针');
  assert.doesNotMatch(
    body,
    /opacity/,
    '整行 opacity 回来了：说明段又会降到 1.87 / 2.0（IR2-E-04）',
  );
  // 行内文字降一档：行名 / 滑杆数值 / 键值行（浏览器源地址）
  const dim = ruleBody(comp, '.dep.off .lbl,', '压暗行文字');
  assert.match(dim, /color:\s*var\(--hm-text-3\)/);
  const sel = comp.slice(
    comp.indexOf('.dep.off .lbl,'),
    comp.indexOf('{', comp.indexOf('.dep.off .lbl,')),
  );
  for (const part of ['.dep.off .lbl', '.dep.off .val', '.dep.off > .k', '.dep.off > .v'])
    assert.ok(sel.includes(part), `压暗行文字规则缺 ${part}`);
  // 说明段本就是三级字，不得在压暗行里再被 opacity / 更淡的颜色压一次
  assert.match(ruleBody(comp, '.setting-row .hnt {', '.hnt'), /color:\s*var\(--hm-text-3\)/);
  assert.doesNotMatch(strip(comp), /\.dep\.off[^{]*\.hnt[^{]*\{/, '压暗行不该再单独改 .hnt');

  // 数值：三级字在卡片上两主题 ≥4.5（设置页整页在 .card 里）；修前整行 .45 的说明段确实 <3
  const tokens = read(TOKENS);
  const dark = ruleBody(tokens, ':root {', 'A 段');
  const light = ruleBody(tokens, "html[data-base='light'] {", 'B 段');
  for (const [label, map] of [
    ['深', tokenTable(dark)],
    ['浅', tokenTable(dark, light)],
  ] as const) {
    const card = [resolveToken(map, '--hm-base'), resolveToken(map, '--hm-surface-1')];
    const t3 = resolveToken(map, '--hm-text-3');
    const r = layered(t3, card);
    assert.ok(r >= 4.5, `${label} 压暗行三级字在卡片上 ${r.toFixed(2)} < 4.5`);
    const old = layered([t3[0], t3[1], t3[2], t3[3] * 0.45], card);
    assert.ok(old < 3, `${label} 修前整行 .45 的说明段本应 <3（实测 ${old.toFixed(2)}）`);
  }
});

/* ───────── IR-E2-05-r1：非文本 UI 元素（WCAG 1.4.11 ≥3:1；实底圆点上的白字按文字 ≥4.5:1） ───────── */

/**
 * 颜色一律从 CSS 规则里现取（var() 走令牌表），表面逐层合成、卡片层算全（r5 验收抓到的假绿：
 * 悬停面漏了卡片那层）。开关 / 滑杆只出现在设置页的 `.card` 里；下拉框另有 base / 页头两种底。
 * 半透明描边按 background-clip 缺省（border-box）叠在元素自己的底上再比。
 * 预设 / 基底 / 强调色 / 色盲方案的运行期矩阵在 skin.test.ts 同名用例。
 */
test('IR-E2-05-r1：引导圆点白字 ≥4.5，下拉箭头 / 开关 / 滑杆 thumb ≥3（两主题 × 真实表面逐层合成）', () => {
  const tokens = read(TOKENS);
  const dark = ruleBody(tokens, ':root {', 'A 段');
  const light = ruleBody(tokens, "html[data-base='light'] {", 'B 段');
  const COMP = 'src/renderer/styles/components-main.css';
  const comp = read(COMP);
  const main = read(MAIN);
  const strip = (s: string): string => s.replace(/\/\*[\s\S]*?\*\//g, '');
  /** 规则体里某条声明的值；缺了就失败（零匹配不许静默通过） */
  const decl = (body: string, prop: string, label: string): string => {
    const m = new RegExp(`(?:^|[\\s;])${prop}:\\s*([^;]+);`).exec(strip(body));
    assert.ok(m, `${label} 缺 ${prop}`);
    return m[1]!.trim();
  };
  const toRgba = (map: Map<string, string>, raw: string, label: string): Rgba => {
    const short = /^#([0-9a-f]{3})$/i.exec(raw);
    if (short) return [...[...short[1]!].map((c) => parseInt(c + c, 16)), 1] as Rgba;
    const ref = /^var\((--[a-z0-9-]+)\)$/.exec(raw);
    if (ref) return resolveToken(map, ref[1]!);
    assert.match(raw, /^(#[0-9a-f]{6}|rgba?\([^)]*\))$/i, `${label} 的颜色写法本测试不认识`);
    return resolveToken(new Map([['--literal', raw]]), '--literal');
  };
  const over = (top: Rgba, bottom: Rgba): Rgba => [
    top[0] * top[3] + bottom[0] * (1 - top[3]),
    top[1] * top[3] + bottom[1] * (1 - top[3]),
    top[2] * top[3] + bottom[2] * (1 - top[3]),
    1,
  ];
  const flatten = (layers: Rgba[]): Rgba => {
    assert.equal(layers[0]![3], 1, '最底层必须不透明');
    return layers.slice(1).reduce((acc, l) => over(l, acc), layers[0]!);
  };
  const solidBorder = (body: string, label: string): string => {
    const m = /(?:^|[\s;])border:\s*1px solid ([^;]+);/.exec(strip(body));
    assert.ok(m, `${label} 缺 1px 实线描边`);
    return m[1]!.trim();
  };

  // 下拉箭头：data URI 里的 stroke（深色一档在 select 本体，浅色一档按 data-base 覆盖）
  const strokeOf = (body: string, label: string): Rgba => {
    const m = /stroke='%23([0-9a-f]{6}|[0-9a-f]{3})'/i.exec(body);
    assert.ok(m, `${label} 的下拉箭头 data URI 里找不到 stroke 颜色`);
    return toRgba(new Map(), `#${m[1]}`, label);
  };
  const selAt = comp.indexOf('\nselect {\n  appearance: none;');
  assert.ok(selAt > 0, 'components-main.css 缺 `select { appearance: none; … }`（下拉箭头那条）');
  const arrows: Record<string, Rgba> = {
    深: strokeOf(comp.slice(selAt, comp.indexOf('}', selAt)), 'select'),
    浅: strokeOf(
      ruleBody(comp, "html[data-base='light'] select {", '浅色下拉箭头'),
      "html[data-base='light'] select",
    ),
  };
  const done = ruleBody(comp, '#onboard-card .step.done .num {', '引导已完成圆点');
  const err = ruleBody(comp, '#onboard-card .step.err .num {', '引导出错圆点');
  const offTrackRule = ruleBody(main, '.switch-knob {', '.switch-knob');
  const offKnobRule = ruleBody(main, '.switch-knob::after {', '.switch-knob::after');
  const onTrackRule = ruleBody(main, '.switch input:checked + .switch-knob {', '开态轨道');
  const onKnobRule = ruleBody(main, '.switch input:checked + .switch-knob::after {', '开态 knob');
  const thumbRule = ruleBody(
    comp,
    "input[type='range']::-webkit-slider-thumb {",
    '.range-wrap 滑杆 thumb',
  );

  const themes: [string, Map<string, string>][] = [
    ['深', tokenTable(dark)],
    ['浅', tokenTable(dark, light)],
  ];
  const rows: string[] = [];
  let checked = 0;
  const need = (what: string, r: number, min: number): void => {
    checked += 1;
    if (r < min) rows.push(`${what}: ${r.toFixed(2)} < ${min}`);
  };
  for (const [label, map] of themes) {
    const tok = (n: string): Rgba => resolveToken(map, n);
    const col = (raw: string, what: string): Rgba => toRgba(map, raw, what);
    const base = tok('--hm-base');
    const card: Rgba[] = [base, tok('--hm-surface-1')];
    const input = tok('--hm-surface-3');

    // ① 首启引导圆点：白色图标 / 数字压实底按文字算；圆点本身对卡片按非文本算
    for (const [name, body] of [
      ['已完成', done],
      ['出错', err],
    ] as const) {
      const bg = col(decl(body, 'background', name), name);
      const fg = col(decl(body, 'color', name), name);
      need(`${label} 引导${name}圆点 字 on 底`, layered(fg, [bg]), 4.5);
      need(`${label} 引导${name}圆点 底 on 卡片`, layered(bg, card), 3);
    }
    // ② 下拉箭头：输入框凹底（surface-3）叠在 base / 卡片 / 页头上
    const layersOf: [string, Rgba[]][] = [
      ['base', [base, input]],
      ['卡片', [...card, input]],
      ['页头', [tok('--hm-base-elevated'), input]],
    ];
    for (const [where, layers] of layersOf)
      need(`${label} 下拉箭头 on 输入框（${where}）`, layered(arrows[label]!, layers), 3);
    // ③ 开关：关态轨道描边对卡片、关态 knob 对关态轨道；开态轨道对卡片、开态 knob 对开态轨道
    const offTrack = [...card, col(decl(offTrackRule, 'background', '.switch-knob'), '关态轨道')];
    const offRing = flatten([...offTrack, col(solidBorder(offTrackRule, '.switch-knob'), '描边')]);
    need(`${label} 开关关态描边 on 卡片`, layered(offRing, [flatten(card)]), 3);
    const offKnob = col(decl(offKnobRule, 'background', '关态 knob'), '关态 knob');
    need(`${label} 开关关态 knob on 关态轨道`, layered(offKnob, offTrack), 3);
    const onTrack = col(decl(onTrackRule, 'background', '开态轨道'), '开态轨道');
    need(`${label} 开关开态轨道 on 卡片`, layered(onTrack, card), 3);
    const onKnob = col(decl(onKnobRule, 'background', '开态 knob'), '开态 knob');
    need(`${label} 开关开态 knob on 开态轨道`, layered(onKnob, [...card, onTrack]), 3);
    // ④ 滑杆 thumb：描边叠在 thumb 自己的底上，对卡片 / 未填轨道（--hm-track）
    const thumbFill = col(decl(thumbRule, 'background', 'thumb'), 'thumb');
    const ring = flatten([thumbFill, col(solidBorder(thumbRule, 'thumb'), 'thumb 描边')]);
    need(`${label} 滑杆 thumb 描边 on 卡片`, layered(ring, [flatten(card)]), 3);
    const unfilled = flatten([...card, tok('--hm-track')]);
    need(`${label} 滑杆 thumb 描边 on 未填轨道`, layered(ring, [unfilled]), 3);
  }
  assert.ok(checked >= 26, `只核算了 ${checked} 对，扫描不作数`);
  assert.deepEqual(rows, [], `不达标（非文本 ≥3:1 / 圆点字 ≥4.5:1）：\n${rows.join('\n')}`);

  // 反证：修前的写法在同一套表面上确实不达标（回退任何一处，上面的矩阵就会变红）
  const d = tokenTable(dark);
  const l = tokenTable(dark, light);
  const white: Rgba = [255, 255, 255, 1];
  assert.ok(layered(white, [resolveToken(d, '--hm-ok')]) < 4.5, '深色 --hm-ok 压白字本应 <4.5');
  const lightCardInput = [
    resolveToken(l, '--hm-base'),
    resolveToken(l, '--hm-surface-1'),
    resolveToken(l, '--hm-surface-3'),
  ];
  assert.ok(layered([153, 153, 153, 1], lightCardInput) < 3, '浅色 #999 箭头本应 <3');
});

/* ───────── D1-08 / D2-01：静态令牌按三种底色（卡片 / 侧栏 / 输入框）× 两主题核算 ───────── */

/**
 * 从一段规则体解析 `--name: value`（prettier 会把长值折行，先压平空白）。
 * 只认本测试需要的四种写法：`#rrggbb`、`rgba(r, g, b, a)`、`var(--x)`、
 * `color-mix(in srgb, var(--x) p%, #fff)`；解析不了就让测试失败。
 */
function tokenTable(...bodies: string[]): Map<string, string> {
  const map = new Map<string, string>();
  for (const body of bodies) {
    const flat = body
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/\s+/g, ' ')
      .replace(/\( /g, '(')
      .replace(/ \)/g, ')');
    for (const m of flat.matchAll(/(--[a-z0-9-]+):\s*([^;]+);/g)) map.set(m[1]!, m[2]!.trim());
  }
  return map;
}

type Rgba = [number, number, number, number];

function resolveToken(map: Map<string, string>, name: string, depth = 0): Rgba {
  assert.ok(depth < 8, `${name} 的 var() 链过深`);
  const raw = map.get(name);
  assert.ok(raw, `令牌表里没有 ${name}`);
  const hex = /^#([0-9a-f]{6})$/i.exec(raw);
  if (hex) return [...[0, 2, 4].map((i) => parseInt(hex[1]!.slice(i, i + 2), 16)), 1] as Rgba;
  const rgba = /^rgba?\(\s*(\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\s*\)$/.exec(raw);
  if (rgba) return [+rgba[1]!, +rgba[2]!, +rgba[3]!, rgba[4] === undefined ? 1 : +rgba[4]];
  const ref = /^var\((--[a-z0-9-]+)\)$/.exec(raw);
  if (ref) return resolveToken(map, ref[1]!, depth + 1);
  const mix = /^color-mix\(in srgb, var\((--[a-z0-9-]+)\) (\d+)%, #fff\)$/.exec(raw);
  if (mix) {
    const c = resolveToken(map, mix[1]!, depth + 1);
    const p = +mix[2]! / 100;
    return [c[0] * p + 255 * (1 - p), c[1] * p + 255 * (1 - p), c[2] * p + 255 * (1 - p), 1];
  }
  assert.fail(`${name} 的值写法本测试不认识：${raw}`);
}

/** 多层合成后的 WCAG 对比度（layers 自底向上；最底层必须不透明） */
function layered(fg: Rgba, layers: Rgba[]): number {
  const over = (top: Rgba, bottom: Rgba): Rgba => [
    top[0] * top[3] + bottom[0] * (1 - top[3]),
    top[1] * top[3] + bottom[1] * (1 - top[3]),
    top[2] * top[3] + bottom[2] * (1 - top[3]),
    1,
  ];
  assert.equal(layers[0]![3], 1, '最底层必须不透明');
  const bg = layers.slice(1).reduce((acc, l) => over(l, acc), layers[0]!);
  const lin = (c: number): number => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const lum = (c: Rgba): number => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
  const a = lum(over(fg, bg));
  const b = lum(bg);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

test('D1-08：两主题的文字 / 状态徽章在卡片、侧栏、输入框、页头上都达 AA 4.5:1（浅色进测试矩阵）', () => {
  const css = read(TOKENS);
  const dark = ruleBody(css, ':root {', 'A 段');
  const light = ruleBody(css, "html[data-base='light'] {", 'B 段');
  const themes: [string, Map<string, string>][] = [
    ['深', tokenTable(dark)],
    ['浅', tokenTable(dark, light)],
  ];
  const rows: string[] = [];
  let checked = 0;
  for (const [label, map] of themes) {
    const tok = (n: string): Rgba => resolveToken(map, n);
    const base = tok('--hm-base');
    const bgs: [string, Rgba[]][] = [
      ['base', [base]],
      ['卡片', [base, tok('--hm-surface-1')]],
      ['侧栏', [tok('--hm-base-sidebar')]],
      ['输入框', [base, tok('--hm-surface-3')]],
      ['页头 / 菜单', [tok('--hm-base-elevated')]],
    ];
    for (const [bgName, layers] of bgs) {
      for (const fg of ['--hm-text', '--hm-text-2', '--hm-text-3']) {
        const r = layered(tok(fg), layers);
        checked += 1;
        if (r < 4.5) rows.push(`${label} ${fg} on ${bgName}: ${r.toFixed(2)}`);
      }
      // 徽章 / chip / 胶囊：`-text` 字压在「底 + 该色 14%」上（tokens.css -soft 公式）
      for (const st of ['ok', 'warn', 'err', 'sample', 'unknown', 'info']) {
        const c = tok(`--hm-${st}`);
        const soft: Rgba = [c[0], c[1], c[2], 0.14];
        const r = layered(tok(`--hm-${st}-text`), [...layers, soft]);
        checked += 1;
        if (r < 4.5)
          rows.push(`${label} --hm-${st}-text on ${st}-soft（${bgName}）: ${r.toFixed(2)}`);
      }
    }
    // IR2-E-03：卡片里再叠一层卡片（战绩 / 对局详情的指标小卡、组卡器过滤区、竞技场摘要块）——
    // 每叠一层 --hm-surface-1 底色抬一档，上面的矩阵只算到一层；三档文字在这一层也要 ≥4.5
    const nested: Rgba[] = [base, tok('--hm-surface-1'), tok('--hm-surface-1')];
    for (const fg of ['--hm-text', '--hm-text-2', '--hm-text-3']) {
      const r = layered(tok(fg), nested);
      checked += 1;
      if (r < 4.5) rows.push(`${label} ${fg} on 嵌套卡面: ${r.toFixed(2)}`);
    }
  }
  assert.ok(checked >= 86, `只核算了 ${checked} 对，扫描不作数`);
  assert.deepEqual(rows, [], `不达 AA：\n${rows.join('\n')}`);
  // 反证：修前深色三级字 rgba(242,242,244,.5) 在嵌套卡面上确实不达标（回退令牌这里就会变红）
  const dark0 = tokenTable(dark);
  const card0 = resolveToken(dark0, '--hm-surface-1');
  assert.ok(
    layered([242, 242, 244, 0.5], [resolveToken(dark0, '--hm-base'), card0, card0]) < 4.5,
    '深色 .5 三级字在嵌套卡面上本应 <4.5（IR2-E-03 实测 4.42）',
  );
});

/* ───────── IR-E2-05：胜率 / 胜负原色作字，D1-08 矩阵没覆盖的表面（悬停行 / 展开行） ───────── */

test('IR-E2-05：胜率 / 胜负「原色作字」都必须走 -text，且在卡片、卡片 + 悬停行、卡片 + 展开行三种表面达 AA', () => {
  const css = read(TOKENS);
  const dark = ruleBody(css, ':root {', 'A 段');
  const light = ruleBody(css, "html[data-base='light'] {", 'B 段');

  // 令牌本身必须指向 -text（不是原始 --hm-ok/--hm-err，那两条要留给需要饱和色的 .bar-fill 背景）
  for (const [name, textOf] of [
    ['--hm-wr-high-text', '--hm-ok-text'],
    ['--hm-wr-low-text', '--hm-err-text'],
  ] as const) {
    assert.match(
      dark,
      new RegExp(`${name}:\\s*var\\(${textOf}\\)`),
      `A 段：${name} 必须指向 ${textOf}`,
    );
  }
  assert.match(dark, /--hm-wr-high:\s*var\(--hm-ok\);/, '--hm-wr-high（背景用）不该被顺手改掉');
  assert.match(dark, /--hm-wr-low:\s*var\(--hm-err\);/, '--hm-wr-low（背景用）不该被顺手改掉');

  // 选择器必须换成 -text 版本
  assert.match(css, /\.wr-high\s*\{\s*color:\s*var\(--hm-wr-high-text\)/, '.wr-high 应作 -text');
  assert.match(css, /\.wr-low\s*\{\s*color:\s*var\(--hm-wr-low-text\)/, '.wr-low 应作 -text');
  const resWin = ruleBody(css, '.res-win {', '.res-win');
  assert.match(
    resWin,
    /var\(--hm-ok-text\)/,
    '.res-win 应作 -text（IR-E2-05，UI-08 当时漏了这条）',
  );
  const resTie = ruleBody(css, '.res-tie {', '.res-tie');
  assert.match(resTie, /var\(--hm-tie-text\)/, '.res-tie 应作 -text');
  const main = read(MAIN);
  const tdWin = ruleBody(main, 'td.win {', 'td.win');
  assert.match(tdWin, /var\(--hm-ok-text\)/, 'td.win 应作 -text（IR-E2-05，UI-08 当时漏了这条）');

  // 对比度：卡片 / 卡片 + 悬停行 / 卡片 + 展开行三种表面，两主题。战绩表、竞技场职业榜都在 .card 里，
  // 行底是 base 之上先叠卡片（--hm-surface-1）再叠悬停 / 展开色——r5 验收打回：此前悬停与展开两种表面
  // 漏了卡片那层（[base, hover] / [base, accent-soft]），深色 --hm-tie-text 算得 4.53 / 4.71 假绿，
  // 真实 DOM 逐层合成是 3.98 / 4.20（raw/E2.md IR-E2-05 的口径就是「卡片 + 悬停」）
  const themes: [string, Map<string, string>][] = [
    ['深', tokenTable(dark)],
    ['浅', tokenTable(dark, light)],
  ];
  const rows: string[] = [];
  let checked = 0;
  for (const [label, map] of themes) {
    const tok = (n: string): Rgba => resolveToken(map, n);
    const base = tok('--hm-base');
    const accent = tok('--hm-accent');
    const accentSoft: Rgba = [accent[0], accent[1], accent[2], 0.14];
    const card = tok('--hm-surface-1');
    const surfaces: [string, Rgba[]][] = [
      ['卡片', [base, card]],
      ['卡片 + 悬停行', [base, card, tok('--hm-surface-hover')]],
      ['卡片 + 展开行', [base, card, accentSoft]],
    ];
    for (const [surfName, layers] of surfaces) {
      for (const fg of ['--hm-wr-high-text', '--hm-wr-low-text', '--hm-ok-text', '--hm-tie-text']) {
        const r = layered(tok(fg), layers);
        checked += 1;
        if (r < 4.5) rows.push(`${label} ${fg} on ${surfName}: ${r.toFixed(2)}`);
      }
    }
  }
  assert.ok(checked >= 20, `只核算了 ${checked} 对，扫描不作数`);
  assert.deepEqual(rows, [], `不达 AA：\n${rows.join('\n')}`);
});

/* ───────── D1-15（= C2-16）：选择器必须有来源；同一选择器不在组件层与页面层各写一份 ───────── */

/**
 * 悬浮层舞台与 HUD 区的死选择器 / 冲突组交接表：2026-09-24 IR-F-14（r5-overlay）已清零——
 * 死选择器（.hud-pill.sp / .arena-draft-cards / .arena-draft-stats / .nm / .l）删除，
 * 8 组同名选择器的重叠属性各留一份。表保留为空：再有交接项登记进来，修掉后照旧必须删。
 */
const PENDING_DEAD_OVERLAY: ReadonlySet<string> = new Set<string>();
const PENDING_DUP_OVERLAY: ReadonlySet<string> = new Set<string>();

/**
 * Rust 源码里的字符串字面量（普通 / 原始 `r#"…"#` / 字节串），跳过注释与字符字面量；转义序列换成空格
 * （`"a\nb"` 不能拼成一个 `anb`）。只给 {@link classProducers} 收集候选 class 用，不是完整的词法分析。
 */
function rustStrings(src: string): string[] {
  const out: string[] = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i]!;
    const next = src[i + 1];
    if (c === '/' && next === '/') {
      const nl = src.indexOf('\n', i);
      i = nl < 0 ? src.length : nl;
      continue;
    }
    if (c === '/' && next === '*') {
      const end = src.indexOf('*/', i + 2);
      i = end < 0 ? src.length : end + 2;
      continue;
    }
    if (c === "'") {
      // 字符字面量（'"'、'\''、'\u{2022}'）整个跳过；否则是生命周期 'a，只跳引号
      const m = /^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/.exec(
        src.slice(i, i + 12),
      );
      i += m ? m[0].length : 1;
      continue;
    }
    if (c === 'r' && (next === '"' || next === '#') && !/[A-Za-z0-9_]/.test(src[i - 1] ?? '')) {
      const m = /^r(#*)"/.exec(src.slice(i, i + 12));
      if (m) {
        const close = `"${m[1]}`;
        const start = i + m[0].length;
        const end = src.indexOf(close, start);
        out.push(src.slice(start, end < 0 ? src.length : end));
        i = end < 0 ? src.length : end + close.length;
        continue;
      }
    }
    if (c === '"') {
      let j = i + 1;
      let s = '';
      while (j < src.length && src[j] !== '"') {
        if (src[j] === '\\') {
          s += ' ';
          j += 2;
        } else {
          s += src[j];
          j += 1;
        }
      }
      out.push(s);
      i = j + 1;
      continue;
    }
    i += 1;
  }
  return out;
}

/**
 * 渲染层能产出的 class 名：HTML 属性值、TS 字符串 / 模板静态段（含动态前后缀）、Rust 输出的 HTML，
 * 以及 hm-ui（r13 起出货的 WASM 主窗；r15 删 TS 主窗后它是 main.css / components-main.css 唯一的 DOM 来源）：
 * Rust 字符串字面量（`view!` 的 `class="…"`、`format!` 的静态段按占位符切出前后缀）、`class:名=` 开关、
 * 两份 trunk 入口页的属性与 boot.js 的字符串。
 */
async function classProducers(): Promise<{
  tokens: Set<string>;
  prefixes: Set<string>;
  suffixes: Set<string>;
}> {
  const ts = await import('typescript');
  const tokens = new Set<string>();
  const prefixes = new Set<string>();
  const suffixes = new Set<string>();
  const add = (s: string): void => {
    for (const t of s.split(/[\s"'`,;:()[\]{}<>=]+/)) if (t) tokens.add(t.replace(/^\./, ''));
  };
  for (const f of [
    'src/renderer/overlay.html',
    'crates/hm-ui/index.html',
    'crates/hm-ui/overlay.html',
  ])
    for (const m of read(f).matchAll(/\s[a-zA-Z-]+="([^"]*)"/g)) add(m[1]!);
  for (const m of read('crates/hm-ui/boot.js').matchAll(/'([^'\n]*)'|"([^"\n]*)"|`([^`]*)`/g))
    add(m[1] ?? m[2] ?? m[3] ?? '');
  const walk = (dir: string, ext: string, out: string[] = []): string[] => {
    for (const e of fs.readdirSync(path.join(ROOT, dir), { withFileTypes: true })) {
      const rel = path.join(dir, e.name);
      if (e.isDirectory() && rel.replaceAll('\\', '/') === STALE_GENERATED_DIR) continue;
      if (e.isDirectory()) walk(rel, ext, out);
      else if (e.name.endsWith(ext) && !e.name.endsWith('.d.ts')) out.push(rel);
    }
    return out;
  };
  // 对拍向量（C1-11）是 Rust 算出的期望值 JSON，属性名（`"w"` / `"l"`…）不是 DOM 产出，不算来源
  const tsFiles = [...walk('src/renderer/src', '.ts'), ...walk('src/shared', '.ts')].filter(
    (f) => f.replaceAll('\\', '/') !== CONTRACT_VECTORS_FILE,
  );
  assert.ok(tsFiles.length > 60, `只扫到 ${tsFiles.length} 个 TS 文件`);
  for (const f of tsFiles) {
    const sf = ts.createSourceFile(
      f,
      fs.readFileSync(path.join(ROOT, f), 'utf8'),
      ts.ScriptTarget.Latest,
      true,
    );
    const visit = (n: import('typescript').Node): void => {
      if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) add(n.text);
      if (ts.isTemplateExpression(n)) {
        const parts = [n.head.text, ...n.templateSpans.map((s) => s.literal.text)];
        parts.forEach((p, i) => {
          add(p);
          const tail = /([A-Za-z0-9_-]+)$/.exec(p);
          if (i < parts.length - 1 && tail && tail[1]!.length >= 2) prefixes.add(tail[1]!);
          const head = /^([A-Za-z0-9_-]+)/.exec(p);
          if (i > 0 && head && head[1]!.length >= 2) suffixes.add(head[1]!);
        });
      }
      if (
        ts.isBinaryExpression(n) &&
        n.operatorToken.kind === ts.SyntaxKind.PlusToken &&
        ts.isStringLiteral(n.left)
      ) {
        const tail = /([A-Za-z0-9_-]+)$/.exec(n.left.text);
        if (tail && tail[1]!.length >= 2) prefixes.add(tail[1]!);
      }
      ts.forEachChild(n, visit);
    };
    visit(sf);
  }
  // hm-ui（主窗 / 悬浮层 WASM 页面）的 view! 里同样写 class="…"；r15 起有只在 hm-ui 里产出的类（外审 U4 引导开关等）
  for (const f of [...walk('crates/hm-app/src', '.rs'), ...walk('crates/hm-ui/src', '.rs')])
    for (const m of fs.readFileSync(path.join(ROOT, f), 'utf8').matchAll(/class=\\?"([^"\\]*)/g))
      add(m[1]!);
  // hm-ui（r15）：字符串字面量照 TS 的口径全收；`format!` 的 `{…}` 占位符当模板插值，切出动态前后缀
  const uiFiles = walk('crates/hm-ui/src', '.rs');
  assert.ok(uiFiles.length > 50, `hm-ui 只扫到 ${uiFiles.length} 个 .rs，扫描不作数`);
  for (const f of uiFiles) {
    const src = fs.readFileSync(path.join(ROOT, f), 'utf8');
    for (const m of src.matchAll(/\bclass:([A-Za-z_][A-Za-z0-9_-]*)/g)) tokens.add(m[1]!);
    for (const s of rustStrings(src)) {
      const parts = s.replace(/\{\{|\}\}/g, ' ').split(/\{[^{}]*\}/);
      parts.forEach((p, i) => {
        add(p);
        const tail = /([A-Za-z0-9_-]+)$/.exec(p);
        if (i < parts.length - 1 && tail && tail[1]!.length >= 2) prefixes.add(tail[1]!);
        const head = /^([A-Za-z0-9_-]+)/.exec(p);
        if (i > 0 && head && head[1]!.length >= 2) suffixes.add(head[1]!);
      });
    }
  }
  return { tokens, prefixes, suffixes };
}

const CSS_FILES = [TOKENS, 'src/renderer/styles/components-main.css', MAIN, COMP_OVERLAY, OVERLAY];

test('D1-15：五份 CSS 的每个类选择器都有 DOM 来源（死样式清零；悬浮层待交接项单列）', async () => {
  const { tokens, prefixes, suffixes } = await classProducers();
  assert.ok(tokens.size > 1500, `只收集到 ${tokens.size} 个候选 class，扫描不作数`);
  const dead = new Map<string, string>();
  let classes = 0;
  for (const rel of CSS_FILES) {
    const css = read(rel).replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));
    for (const m of css.matchAll(/([^{}]+)\{/g)) {
      const sel = m[1]!;
      if (/^\s*@/.test(sel)) continue;
      for (const cm of sel.matchAll(/\.(-?[_a-zA-Z][_a-zA-Z0-9-]*)/g)) {
        const name = cm[1]!;
        classes += 1;
        if (tokens.has(name)) continue;
        if ([...prefixes].some((p) => name.startsWith(p) && name.length > p.length)) continue;
        if ([...suffixes].some((s) => name.endsWith(s) && name.length > s.length)) continue;
        if (!dead.has(name)) {
          const line = css.slice(0, (m.index ?? 0) + (cm.index ?? 0)).split('\n').length;
          dead.set(name, `${rel}:${line}`);
        }
      }
    }
  }
  assert.ok(classes > 1500, `只扫到 ${classes} 处类选择器，扫描不作数`);
  const unexpected = [...dead]
    .filter(([n]) => !PENDING_DEAD_OVERLAY.has(n))
    .map(([n, at]) => `.${n}（${at}）`);
  assert.deepEqual(unexpected, [], '这些选择器全仓零来源：');
  const resolved = [...PENDING_DEAD_OVERLAY].filter((n) => !dead.has(n));
  assert.deepEqual(resolved, [], '交接表里这些已经有来源 / 已删，请从 PENDING_DEAD_OVERLAY 移除：');
});

/** 规则体按选择器拆开（@media 内的规则不参与：那是有意的条件覆盖） */
function topLevelRules(rel: string): Map<string, Map<string, string>> {
  const css = read(rel).replace(/\/\*[\s\S]*?\*\//g, '');
  const out = new Map<string, Map<string, string>>();
  let depth = 0;
  let i = 0;
  let start = 0;
  while (i < css.length) {
    const ch = css[i]!;
    if (ch === '{') {
      const head = css.slice(start, i).trim();
      if (depth === 0 && !head.startsWith('@')) {
        const close = css.indexOf('}', i);
        const body = css.slice(i + 1, close);
        const props = new Map<string, string>();
        for (const d of body.split(';')) {
          const k = d.indexOf(':');
          if (k > 0) props.set(d.slice(0, k).trim(), d.slice(k + 1).trim());
        }
        for (const s of head.split(',').map((x) => x.trim().replace(/\s+/g, ' '))) {
          const prev = out.get(s) ?? new Map<string, string>();
          for (const [k, v] of props) prev.set(k, v);
          out.set(s, prev);
        }
        i = close + 1;
        start = i;
        continue;
      }
      depth += 1;
      start = i + 1;
    } else if (ch === '}') {
      depth = Math.max(0, depth - 1);
      start = i + 1;
    } else if (ch === ';' && depth === 0) {
      start = i + 1;
    }
    i += 1;
  }
  return out;
}

test('D1-15：同一选择器不在组件层与页面层各写一份同名属性（后者静默覆盖前者，改一处不生效）', () => {
  const pairs: [string, string, ReadonlySet<string>][] = [
    ['src/renderer/styles/components-main.css', MAIN, new Set()],
    [COMP_OVERLAY, OVERLAY, PENDING_DUP_OVERLAY],
  ];
  const bad: string[] = [];
  const stillPending = new Set<string>();
  for (const [a, b, pending] of pairs) {
    const A = topLevelRules(a);
    const B = topLevelRules(b);
    assert.ok(A.size > 80 && B.size > 80, `${a} / ${b} 规则数异常，扫描不作数`);
    for (const [sel, props] of A) {
      const other = B.get(sel);
      if (!other) continue;
      const overlap = [...props.keys()].filter((k) => other.has(k));
      if (!overlap.length) continue;
      if (pending.has(sel)) {
        stillPending.add(sel);
        continue;
      }
      bad.push(`${sel}：${overlap.join(', ')}（${path.basename(a)} ↔ ${path.basename(b)}）`);
    }
  }
  assert.deepEqual(bad, [], '冲突声明（各留一份）：');
  const resolved = [...PENDING_DUP_OVERLAY].filter((s) => !stillPending.has(s));
  assert.deepEqual(resolved, [], '交接表里这些冲突已消除，请从 PENDING_DUP_OVERLAY 移除：');
});

test('D1-15：C 段退役的 13 个旧名在渲染层零残留（声明与 var() 引用都不许回来）', () => {
  const files = [
    TOKENS,
    MAIN,
    OVERLAY,
    COMP_OVERLAY,
    'src/renderer/styles/components-main.css',
    'src/renderer/overlay.html',
    ...walkTs('src/renderer/src', []),
    ...walkTs('src/shared', []),
  ];
  assert.ok(files.length > 60, `扫描面只有 ${files.length} 个文件，扫描不作数`);
  const hits: string[] = [];
  for (const rel of files) {
    const text = stripComments(fs.readFileSync(path.join(ROOT, rel), 'utf8'));
    for (const name of RETIRED_LEGACY) {
      const re = new RegExp(`(?:var\\(|^\\s*)${name}(?![\\w-])`, 'm');
      if (re.test(text)) hits.push(`${rel} ${name}`);
    }
  }
  assert.deepEqual(hits, [], '旧名又回来了：');
});

test('D1-21：战绩行的键盘焦点环画在格子里（inset），不再落到会被横向滚动容器裁掉的 outline', () => {
  const css = stripComments(read('src/renderer/styles/components-main.css'));
  // UI-17 摘掉 tr 的 role=button 之后，专给它的焦点规则已不命中任何行
  assert.doesNotMatch(css, /tr\[role='button'\]/, '死选择器 tr[role=button] 还在');
  const body = ruleBody(css, 'tr.match-row:focus-visible > td {', 'components-main.css');
  assert.match(body, /box-shadow:[^;]*inset 0 2px 0 var\(--hm-accent\)/);
  assert.match(body, /inset 0 -2px 0 var\(--hm-accent\)/);
  for (const edge of ['first-child', 'last-child'])
    assert.ok(
      css.includes(`tr.match-row:focus-visible > td:${edge} {`),
      `首尾格要补左右边（${edge}）`,
    );
  assert.match(
    ruleBody(css, 'tr.match-row:focus-visible {', 'components-main.css'),
    /outline:\s*none/,
    '行本身的 outline 要关掉，否则两层框',
  );
});

test('D2-05：舞台容器把文字 / 语义色重映射到 --hm-stage-*，A 段有深色默认值、B 段不覆盖', () => {
  const tokens = read(TOKENS);
  const dark = ruleBody(tokens, ':root {', 'A 段');
  const light = ruleBody(tokens, "html[data-base='light'] {", 'B 段');
  const remapped = ['text', 'text-2', 'text-3', 'line'];
  for (const s of ['ok', 'warn', 'err', 'sample', 'unknown'])
    remapped.push(s, `${s}-text`, `${s}-line`);
  for (const key of remapped) {
    assert.ok(dark.includes(`--hm-stage-${key}:`), `A 段缺 --hm-stage-${key}`);
    assert.ok(!light.includes(`--hm-stage-${key}:`), `B 段不得覆盖 --hm-stage-${key}（舞台恒深）`);
  }
  // 舞台的默认文字是深色版：浅字
  assert.equal(tokenHex(dark, '--hm-stage-text', 'A 段'), '#f2f2f4');

  const css = read(OVERLAY);
  const body = ruleBody(css, '.arena-draft-stage,\n.mulligan-stage {', 'overlay.css 舞台重映射');
  for (const key of remapped)
    assert.ok(
      body.includes(`--hm-${key}: var(--hm-stage-${key});`),
      `舞台容器没把 --hm-${key} 换成 --hm-stage-${key}`,
    );
  // 重映射块不能抢在主规则前面：renderShellFixes 按首个 `.mulligan-stage {` 锁主规则体
  assert.ok(
    css.indexOf('.mulligan-stage {') < css.indexOf('.arena-draft-stage,\n.mulligan-stage {'),
  );
  // 拖柄与舞台格同一块深底（浅色皮肤下不再是白圆片压浅字）
  for (const sel of [
    '.arena-draft-stage .arena-draft-handle {',
    '.mulligan-stage .mulligan-handle {',
  ])
    assert.match(ruleBody(css, sel, sel), /background: var\(--hm-stage-bg\)/);
});
