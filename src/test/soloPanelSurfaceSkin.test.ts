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
 *
 * IR-H2-02-r2 补第三件：卡图行卡名（白字 / 行态字 + 底片）在「象牙 + 深色基底」「象牙 + 跟随系统深色」
 * 下，全屏层与独立窗都 ≥4.5:1。那两组主窗是深底、面板仍是象牙浅面，而底片只认 `data-base='light'`
 * （主窗底色）——白字卡名压浅名牌区 1.22:1（r5 验收实测）。这里在 happy-dom 里跑真注入器
 * （renderer/skin.ts）与真卡牌行（shared/cardRow），按悬浮层宿主真实加载的样式表做层叠
 * （fixtures/cssCascade）取卡名字色与底片，合成到名牌区 / 卡图区 × 黑白两端卡图上算比值。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';
import {
  customProperty,
  hostSheets,
  inheritedValue,
  loadRules,
  usedValue,
  type CascadeEnv,
} from './fixtures/cssCascade';
import {
  baseSwitchPatch,
  contrast,
  deriveSimple,
  over,
  parseColor,
  presetBgColor,
  presetSkin,
  PRESET_IDS,
  resolveColor,
  skinToCssVars,
  SKIN_SETTING_DEFAULTS,
  type SkinSettings,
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

/* ───────────────────────── IR-H2-02-r2：象牙 + 深色基底的卡名 ───────────────────────── */

interface SkinInjector {
  applySkinFromSettings(s: Record<string, unknown>): unknown;
  prefersLightScheme(): boolean;
}

interface CardRowModule {
  buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
  buildUnknownRow(rowClass: string, count: number): HTMLElement;
}

type Rgb = ReturnType<typeof tripleOf>;

/** 画廊点「象牙」写下的那组简单层键（appSettings.presetPatch 同口径），再按设置页切「基底」的补丁切到 next */
function ivoryThen(next: 'dark' | 'auto', prefersLight: boolean): SkinSettings {
  const ivory = presetSkin('ivory');
  const picked: SkinSettings = {
    ...SKIN_SETTING_DEFAULTS,
    skinPreset: 'ivory',
    skinBase: ivory.base,
    skinAccent: resolveColor(ivory.accent.color, ivory.base, SKIN_SETTING_DEFAULTS.skinAccent),
    skinBgColor: resolveColor(
      ivory.surface.baseColor,
      ivory.base,
      SKIN_SETTING_DEFAULTS.skinBgColor,
    ),
  };
  return { ...picked, ...baseSwitchPatch(picked, next, prefersLight) };
}

/** CSS 颜色字面量 → Rgb；未声明 / transparent 记全透明（= 没有底片） */
function colorOf(value: string | undefined, what: string): Rgb {
  if (value === undefined || value === 'transparent' || value === 'none')
    return { r: 0, g: 0, b: 0, a: 0 };
  const c = parseColor(value);
  assert.ok(c, `${what}：解析不了颜色 ${value}`);
  return c;
}

/**
 * 在一个宿主（全屏悬浮层 / 独立面板窗）里跑真注入器 + 真卡牌行，返回卡名与未知宝石「?」低于 4.5:1 的组合。
 * 合成底同 lightTileRowStates：名牌区（shade .96 压在卡图上）与卡图区（长卡名伸进贴右的全亮原画），
 * 卡图像素取黑白两端；底片（若有）叠在合成底上，字色再叠在底片上。
 */
async function tileNameFailures(
  host: 'overlay' | 'solo',
  settings: SkinSettings,
  systemLight: boolean,
): Promise<{ bad: string[]; checked: number }> {
  const env: CascadeEnv = { rules: loadRules(hostSheets('overlay')), containerWidth: 1000 };
  return withDom('<div id="host"></div>', async ({ window, document, byId }) => {
    // happy-dom 缺省按浅色回答 prefers-color-scheme：钉成用例要的系统深浅色（「跟随系统」靠它落档）
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: (query: string) => ({
        matches: systemLight && query.includes('light'),
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      }),
    });
    const html = document.documentElement;
    html.setAttribute('data-host', 'overlay');
    if (host === 'solo') document.body.classList.add('solo-panel');
    const skin = await importRenderer<SkinInjector>('skin.js', { fresh: true });
    assert.equal(skin.prefersLightScheme(), systemLight, '系统深浅色桩没生效，扫描不作数');
    skin.applySkinFromSettings({ ...settings, overlayOpacity: 0.85 });

    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const style = { rowClass: 'row', premiumNameTitle: (n: string) => n };
    const known = rows.buildCardRow(style, {
      cardId: 'CS2_024',
      name: '寒冰箭',
      cost: 2,
      right: '1',
    });
    known.classList.add('known'); // 对手面板在 buildCardRow 的行上追加（overlayOppDom 锁着）
    const samples: [string, HTMLElement][] = [
      [
        '常规',
        rows.buildCardRow(style, { cardId: 'CS2_029', name: '火球术', cost: 4, right: '1' }),
      ],
      [
        '关联',
        rows.buildCardRow(style, {
          cardId: 'CS2_023',
          name: '奥术智慧',
          cost: 3,
          right: '1',
          linked: true,
        }),
      ],
      ['已知', known],
      [
        '已用尽',
        rows.buildCardRow(style, {
          cardId: 'CS2_022',
          name: '变形术',
          cost: 4,
          right: '0',
          depleted: true,
        }),
      ],
      ['身份未知', rows.buildUnknownRow('row', 2)],
    ];
    const hostEl = byId('host');
    for (const [, row] of samples) hostEl.append(row);

    // 名牌区 shade 恒 .96（lightTileRowStates 锁着 tokens.css 的这个站点）
    const shade: Rgb = {
      ...tripleOf(html.style.getPropertyValue('--hm-shade-rgb').trim()),
      a: 0.96,
    };
    const unders: { label: string; rgb: Rgb }[] = [];
    for (const px of [0, 255]) {
      const art: Rgb = { r: px, g: px, b: px, a: 1 };
      unders.push({ label: `名牌区/卡图${px}`, rgb: over(shade, art) });
      unders.push({ label: `卡图区/卡图${px}`, rgb: art });
    }
    const bad: string[] = [];
    let checked = 0;
    for (const [label, row] of samples) {
      const span = row.querySelector('.name > span');
      assert.ok(span, `${label}行：没有 .name > span，结构变了`);
      const fgText = inheritedValue(span, 'color', env);
      const fg = colorOf(fgText, `${label}行卡名字色`);
      assert.ok(fg.a > 0, `${label}行：取不到卡名字色，扫描不作数`);
      const backingText = usedValue(span, 'background', env);
      const backing = colorOf(backingText, `${label}行卡名底片`);
      for (const u of unders) {
        checked += 1;
        const ratio = contrast(fg, over(backing, u.rgb));
        if (ratio < 4.5)
          bad.push(
            `${host} ${label}行（字 ${fgText} · 底片 ${backingText ?? '无'}）${u.label}：${ratio.toFixed(2)}:1`,
          );
      }
    }
    // 未知宝石「?」：压在 --hm-gem-unknown 深灰渐变上（皮肤不改它），两端色标都要读得出
    const gem = samples[4]![1].querySelector('.gem.r-unknown');
    assert.ok(gem, '身份未知行没有 .gem.r-unknown，结构变了');
    const gemText = inheritedValue(gem, 'color', env);
    const gemFg = colorOf(gemText, '未知宝石字色');
    const stops = [
      ...(customProperty(gem, '--hm-gem-unknown', env) ?? '').matchAll(/#[0-9a-f]{6}/gi),
    ];
    assert.equal(stops.length, 2, '取不到 --hm-gem-unknown 的两端色标，扫描不作数');
    for (const stop of stops) {
      checked += 1;
      const ratio = contrast(gemFg, colorOf(stop[0], '未知宝石底'));
      if (ratio < 4.5)
        bad.push(`${host} 未知宝石「?」（${gemText} 压 ${stop[0]}）：${ratio.toFixed(2)}:1`);
    }
    return { bad, checked };
  });
}

for (const [title, next] of [
  ['象牙 + 深色基底', 'dark'],
  ['象牙 + 跟随系统（系统深色）', 'auto'],
] as const) {
  test(`IR-H2-02-r2：${title}——全屏层与独立窗的卡图行卡名 ≥4.5:1（面板是象牙浅面，底片不能只认主窗 data-base）`, async () => {
    const settings = ivoryThen(next, false);
    // 前提：这一组确实是「主窗深底 + 面板浅面」，否则锁的不是验收实测的那个组合
    const skinJson = deriveSimple(settings, false);
    assert.equal(skinJson.base, 'dark', `${title}：简单层没有落到深色基底，前提变了`);
    assert.equal(
      skinJson.overlay.surfaceRgb,
      '244 244 248',
      `${title}：面板面不再是象牙浅面，前提变了`,
    );
    let checked = 0;
    const bad: string[] = [];
    for (const host of ['overlay', 'solo'] as const) {
      const r = await tileNameFailures(host, settings, false);
      checked += r.checked;
      bad.push(...r.bad);
    }
    assert.ok(checked >= 40, `只核算了 ${checked} 组，扫描不作数`);
    assert.deepEqual(bad, [], `${title}：这些卡名 / 宝石字读不出`);
  });
}

test('IR-H2-02-r2：不回退——石板 + 浅色基底（深面板、浅主窗，IR-H2-02-r1 那一组）卡名照旧 ≥4.5:1', async () => {
  const settings: SkinSettings = {
    ...SKIN_SETTING_DEFAULTS,
    skinPreset: 'slate',
    skinBase: 'light',
    skinBgColor: presetBgColor('slate', 'light'),
  };
  let checked = 0;
  const bad: string[] = [];
  for (const host of ['overlay', 'solo'] as const) {
    const r = await tileNameFailures(host, settings, false);
    checked += r.checked;
    bad.push(...r.bad);
  }
  assert.ok(checked >= 40, `只核算了 ${checked} 组，扫描不作数`);
  assert.deepEqual(bad, [], '石板 + 浅色：这些卡名 / 宝石字读不出（本修不该撤掉它原有的底片）');
});
