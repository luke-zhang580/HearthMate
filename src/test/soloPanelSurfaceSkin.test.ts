/**
 * IR-H2-02-r1：独立面板窗（`body.solo-panel`）的面积色 RGB 源必须是皮肤注入的那一份。
 *
 * 皮肤把 `--hm-surface-rgb` 与三级文字令牌一起写在 `<html>` 的行内样式上（renderer/skin.ts
 * applySkin），文字令牌按同一份 `overlay.surfaceRgb` 校对比度（shared/skin.skinToCssVars 的
 * contrastBg）。样式表里若有规则直接命中 `<body class="solo-panel">` 并重设 `--hm-surface-rgb`，
 * 独立窗里的面板就不再继承 `<html>` 的注入值：非「象牙」预设 + 浅色基底时，
 * `html[data-base='light'] body.solo-panel` 把面刷成 244 244 248，文字却还是按深面取的浅字——
 * 浅面配浅字（约 1.02:1，独立审阅 FIX-r4 附记 ②）。全屏悬浮层不受影响：那几条缺省值挂在
 * `html[data-host='overlay']` 上，与行内注入同一个元素，行内样式天然胜出。
 *
 * 锁两件事（不起悬浮层入口，单独一个文件）：
 *   ① 悬浮层宿主加载的样式表里，没有任何常规规则在 body.solo-panel 上重设 `--hm-surface-rgb`（深浅两种基底）；
 *   ② 按上面的层叠算出独立窗面板的实际面色：全部预设 × 深浅两种基底，`--hm-text` / `--hm-text-2` ≥4.5:1。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { withDom } from './fixtures/dom';
import {
  contrast,
  deriveSimple,
  parseColor,
  presetBgColor,
  PRESET_IDS,
  skinToCssVars,
  SKIN_SETTING_DEFAULTS,
} from '../shared/skin.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

interface SurfaceRule {
  selector: string;
  value: string;
}

/** 悬浮层宿主按 `<link rel="stylesheet">` 顺序加载的样式表 */
function overlaySheets(): string[] {
  const html = read('src/renderer/overlay.html');
  const hrefs = [...html.matchAll(/<link rel="stylesheet" href="\.\/(styles\/[\w-]+\.css)"/g)].map(
    (m) => `src/renderer/${m[1]!}`,
  );
  assert.ok(hrefs.length >= 3, `overlay.html 只找到 ${hrefs.length} 张样式表，扫描不作数`);
  return hrefs;
}

/** 常规规则里声明 `--hm-surface-rgb` 的（去注释；`@media` / `@supports` 整块剔除，条件样式不参与） */
function surfaceRules(): SurfaceRule[] {
  const out: SurfaceRule[] = [];
  for (const rel of overlaySheets()) {
    let src = read(rel).replace(/\/\*[\s\S]*?\*\//g, '');
    for (;;) {
      const at = src.search(/@(?:media|supports)[^{]*\{/);
      if (at < 0) break;
      let i = src.indexOf('{', at);
      let depth = 0;
      for (; i < src.length; i += 1) {
        if (src[i] === '{') depth += 1;
        else if (src[i] === '}') {
          depth -= 1;
          if (depth === 0) break;
        }
      }
      src = src.slice(0, at) + src.slice(i + 1);
    }
    for (const m of src.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      const decl = /(?:^|;)\s*--hm-surface-rgb\s*:\s*([^;]+)/.exec(m[2]!);
      if (!decl) continue;
      for (const selector of m[1]!.split(',').map((s) => s.trim().replace(/\s+/g, ' ')))
        if (selector) out.push({ selector, value: decl[1]!.trim() });
    }
  }
  // 缺省值（主窗 / 悬浮层宿主 / 浅色 B 段）一定在：扫不到就是解析坏了
  assert.ok(out.length >= 3, `只找到 ${out.length} 条 --hm-surface-rgb 声明，扫描不作数`);
  return out;
}

function tripleOf(v: string): { r: number; g: number; b: number; a: number } {
  const [r, g, b] = v.split(' ').map(Number);
  assert.ok(
    [r, g, b].every((n) => Number.isFinite(n)),
    `不是 "r g b" 三元组：${v}`,
  );
  return { r: r!, g: g!, b: b!, a: 1 };
}

type Base = 'dark' | 'light';

test('IR-H2-02-r1：独立面板窗的面色继承皮肤注入值——样式表不得在 body.solo-panel 上重设 --hm-surface-rgb', async () => {
  const rules = surfaceRules();
  // 基底 → 命中 <body class="solo-panel"> 并重设面色的规则（按加载顺序；特异性这里不细分，有一条就是错）
  const overrides = new Map<Base, SurfaceRule[]>();
  await withDom('<div id="probe"></div>', ({ document }) => {
    const html = document.documentElement;
    html.setAttribute('data-host', 'overlay');
    document.body.className = 'solo-panel';
    // 反证：选择器匹配本身在工作（全屏悬浮层的缺省值就挂在 html[data-host='overlay'] 上）
    assert.ok(html.matches("html[data-host='overlay']"), 'happy-dom 选择器匹配没生效，扫描不作数');
    for (const base of ['dark', 'light'] as const) {
      if (base === 'light') html.setAttribute('data-base', 'light');
      else html.removeAttribute('data-base');
      const hit: SurfaceRule[] = [];
      for (const r of rules) {
        let matched: boolean;
        try {
          matched = document.body.matches(r.selector);
        } catch {
          matched = false; // 伪元素之类 happy-dom 不认的选择器：命不中 body
        }
        if (matched) hit.push(r);
      }
      overrides.set(base, hit);
    }
  });

  for (const base of ['dark', 'light'] as const) {
    assert.deepEqual(
      overrides.get(base)!.map((r) => r.selector),
      [],
      `基底 ${base}：这些规则在独立面板窗的 <body> 上重设了 --hm-surface-rgb，盖掉皮肤注入值`,
    );
  }

  // 实际面色 = 命中 body 的最后一条规则（若有），否则继承 <html> 行内的注入值
  const bad: string[] = [];
  let checked = 0;
  for (const base of ['dark', 'light'] as const) {
    for (const preset of PRESET_IDS) {
      const vars = skinToCssVars(
        deriveSimple({
          ...SKIN_SETTING_DEFAULTS,
          skinPreset: preset,
          skinBase: base,
          skinBgColor: presetBgColor(preset, base),
        }),
        'solo',
        {},
      );
      const hit = overrides.get(base)!;
      const surface = tripleOf(hit.length ? hit[hit.length - 1]!.value : vars['--hm-surface-rgb']!);
      for (const key of ['--hm-text', '--hm-text-2']) {
        const fg = parseColor(vars[key]);
        assert.ok(fg, `${preset}/${base}：${key} 解析不了（${vars[key]}）`);
        checked += 1;
        const ratio = contrast(fg, surface);
        if (ratio < 4.5)
          bad.push(
            `${base}/${preset} ${key} ${vars[key]} 压面色 ${surface.r} ${surface.g} ${surface.b}：${ratio.toFixed(2)}:1`,
          );
      }
    }
  }
  assert.ok(checked >= 20, `只核算了 ${checked} 组，扫描不作数`);
  assert.deepEqual(bad, [], '独立面板窗里这些组合是浅面配浅字 / 深面配深字');
});
