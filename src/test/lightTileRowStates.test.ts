/**
 * IR-H2-02：浅色皮肤下卡图行的三种行态（关联 / 已知、身份未知、已用尽）卡名与未知宝石「?」要读得出。
 *
 * 浅色皮肤给卡图行的卡名垫了 55% 黑底片（`--hm-tile-text-bg`），默认白字没问题；但行态色仍按
 * 浅色调色板取深色（强调深蓝 / 二级深灰 / 三级深灰），全压在黑底片上——「象牙」下对手已揭示
 * 牌名 1.77:1、「身份未知」2.39:1；未知宝石「?」是深灰字压深灰渐变，1.49:1（独立审阅 §8.2）。
 * 主窗卡组页的 `.deck-row.unknown` / `.deck-row.depleted` 吃的是同一张底片名单，同一个毛病。
 *
 * 做法同 overlayUiLocks 的 D2-06：从宿主真正加载的 CSS 里按特异性取「这一行态卡名的字色 /
 * 底片」与「未知宝石的字色」，用 skinToCssVars 的真实令牌解析，底片合成到卡图行上后算 WCAG
 * 比值。合成底取两处 × 黑白两端卡图像素：名牌区（shade .96 压在卡图 / 行底上）与卡图区
 * （长卡名伸进贴右的全亮原画，shade 趋于 0）。全部预设 × 浅色基底、悬浮层与主窗两个宿主都要 ≥4.5:1。
 *
 * 单独一个文件（编排口径）：DOM 段只开一次窗口、**不起悬浮层入口**（入口是页面级单例）——
 * 行直接由 shared/cardRow 造，锁住上面算术里用到的选择器咬得住真实结构，否则锁的是空气。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';
import {
  contrast,
  deriveSimple,
  over,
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

interface Rgb {
  r: number;
  g: number;
  b: number;
  a: number;
}
interface Rule {
  selectors: string[];
  body: string;
}

const LIGHT = "html[data-base='light']";

/**
 * 宿主按序加载的样式表（相对仓库根）。主窗：r15 起只有 WASM 页 `crates/hm-ui/index.html`（首帧骨架静态挂主窗三张表，
 * trunk 把 src/renderer/styles 原样拷进产物 styles/），按其 `<link rel="stylesheet">` 顺序。
 * 悬浮层：r15 起 TS 悬浮层页 `src/renderer/overlay.html` 已删，hm-ui 悬浮层页不挂静态样式表、由 `boot.rs` 按页插入，
 * 所以改读 `crates/hm-ui/src/boot.rs` 的 `Self::Overlay => [ … ]`（同 hm-contract `tests/css_locks.rs` 的 `overlay_sheets`）。
 */
function hostSheets(host: 'index' | 'overlay'): string[] {
  if (host === 'overlay') {
    const list = /Self::Overlay => \[([^\]]*)\]/.exec(read('crates/hm-ui/src/boot.rs'))?.[1] ?? '';
    const sheets = [...list.matchAll(/"([\w-]+\.css)"/g)].map(
      (m) => `src/renderer/styles/${m[1]!}`,
    );
    assert.ok(sheets.length >= 3, `boot.rs 的悬浮层只找到 ${sheets.length} 张样式表，扫描不作数`);
    return sheets;
  }
  const html = read('crates/hm-ui/index.html');
  const hrefs = [...html.matchAll(/<link rel="stylesheet" href="\.\/(styles\/[\w-]+\.css)"/g)].map(
    (m) => `src/renderer/${m[1]!}`,
  );
  assert.ok(hrefs.length >= 3, `${host}.html 只找到 ${hrefs.length} 张样式表，扫描不作数`);
  return hrefs;
}

/**
 * 平铺出常规规则（去注释；`@media` / `@supports` 整块剔除——forced-colors 之类条件样式不参与
 * 常规配色核算）。选择器按逗号拆开并压平空白。
 */
function plainRules(files: readonly string[]): Rule[] {
  const out: Rule[] = [];
  for (const rel of files) {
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
      out.push({
        selectors: m[1]!
          .split(',')
          .map((s) => s.trim().replace(/\s+/g, ' '))
          .filter(Boolean),
        body: m[2]!,
      });
    }
  }
  assert.ok(out.length > 100, `只平铺出 ${out.length} 条规则，扫描不作数`);
  return out;
}

/** 规则体里某属性的声明值（同体内后写的胜出；值里的换行压平） */
function declOf(body: string, prop: string): string | undefined {
  let found: string | undefined;
  for (const d of body.split(';')) {
    const i = d.indexOf(':');
    if (i < 0) continue;
    if (d.slice(0, i).trim() === prop)
      found = d
        .slice(i + 1)
        .trim()
        .replace(/\s+/g, ' ');
  }
  return found;
}

/**
 * 按候选选择器从高到低的特异性取某属性：第一个有声明的档位胜出，档内按加载顺序后写的胜出。
 * 档位由调用方按特异性排好（这里不重算特异性，只认写明的几个选择器）。
 */
function cascade(
  rules: readonly Rule[],
  tiers: readonly string[],
  prop: string,
): { value: string; selector: string } | undefined {
  for (const selector of tiers) {
    let value: string | undefined;
    for (const r of rules) {
      if (!r.selectors.includes(selector)) continue;
      value = declOf(r.body, prop) ?? value;
    }
    if (value !== undefined) return { value, selector };
  }
  return undefined;
}

/** CSS 颜色值 → Rgb：支持 `var(--x)`、`rgba(var(--x) / a)`（x 为 "r g b" 三元组）与字面色 */
function resolveColor(value: string, vars: Record<string, string>): Rgb {
  const v = value.trim();
  const ref = /^var\((--[\w-]+)\)$/.exec(v);
  if (ref) {
    const next = vars[ref[1]!];
    assert.ok(next !== undefined, `皮肤令牌表里没有 ${ref[1]!}`);
    return resolveColor(next, vars);
  }
  const tri = /^rgba\(\s*var\((--[\w-]+)\)\s*\/\s*([\d.]+)\s*\)$/.exec(v);
  if (tri) {
    const rgb = (vars[tri[1]!] ?? '').split(' ').map(Number);
    assert.ok(
      rgb.length === 3 && rgb.every((n) => Number.isFinite(n)),
      `${tri[1]!} 不是 "r g b" 三元组`,
    );
    return { r: rgb[0]!, g: rgb[1]!, b: rgb[2]!, a: Number(tri[2]) };
  }
  const c = parseColor(v);
  assert.ok(c, `解析不了颜色：${v}`);
  return c;
}

function tripleOf(v: string | undefined, a: number): Rgb {
  const [r, g, b] = (v ?? '').split(' ').map(Number);
  assert.ok(
    [r, g, b].every((n) => Number.isFinite(n)),
    `不是 "r g b" 三元组：${v}`,
  );
  return { r: r!, g: g!, b: b!, a };
}

/** 卡名底片下面的合成底：名牌区（shade .96）与卡图区（无 shade），卡图像素取黑白两端 */
function underlays(vars: Record<string, string>): { label: string; rgb: Rgb }[] {
  const shade = tripleOf(vars['--hm-shade-rgb'], 0.96);
  const out: { label: string; rgb: Rgb }[] = [];
  for (const px of [0, 255]) {
    const art: Rgb = { r: px, g: px, b: px, a: 1 };
    out.push({ label: `名牌区/卡图${px}`, rgb: over(shade, art) });
    out.push({ label: `卡图区/卡图${px}`, rgb: art });
  }
  return out;
}

/** 每个预设在浅色基底下的皮肤令牌（底色取该预设的浅色底，避免 deriveSimple 按底色翻回深色） */
function lightVars(host: 'main' | 'overlay'): { preset: string; vars: Record<string, string> }[] {
  return PRESET_IDS.map((preset) => ({
    preset,
    vars: skinToCssVars(
      deriveSimple({
        ...SKIN_SETTING_DEFAULTS,
        skinPreset: preset,
        skinBase: 'light',
        skinBgColor: presetBgColor(preset, 'light'),
      }),
      host,
      {},
    ),
  }));
}

/** 行态 → 该宿主的卡名字色 / 底片候选（特异性从高到低） */
const ROW_STATES: { host: 'main' | 'overlay'; cls: string; base: string }[] = [
  { host: 'overlay', cls: '.row.linked', base: '.row' },
  { host: 'overlay', cls: '.row.known', base: '.row' },
  { host: 'overlay', cls: '.row.unknown', base: '.row' },
  { host: 'overlay', cls: '.row.depleted', base: '.row' },
  { host: 'main', cls: '.deck-row.unknown', base: '.deck-row' },
  { host: 'main', cls: '.deck-row.depleted', base: '.deck-row' },
  { host: 'main', cls: '.hm-cardrow.depleted', base: '.hm-cardrow' },
];

/** 未知宝石「?」的字色候选（特异性从高到低；`.gem.r-unknown` 两个宿主都挂） */
const GEM_TIERS: Record<'main' | 'overlay', string[]> = {
  overlay: [
    `${LIGHT} .row.unknown .gem`,
    `${LIGHT} .gem.r-unknown`,
    '.row.unknown .gem',
    '.gem.r-unknown',
  ],
  main: [
    `${LIGHT} .deck-row.unknown .gem`,
    `${LIGHT} .gem.r-unknown`,
    '.deck-row.unknown .gem',
    '.gem.r-unknown',
  ],
};

test('IR-H2-02：浅色皮肤下卡图行三种行态的卡名、未知宝石「?」对比度 ≥4.5（全部预设 × 两个宿主）', () => {
  const tokens = read('src/renderer/styles/tokens.css');
  // 合成模型的前提：名牌区 shade 恒 .96（改了这里要同步改 underlays）
  assert.match(tokens, /rgba\(var\(--hm-shade-rgb\) \/ 0\.96\) 100%/, '名牌区 shade 不再是 .96');
  // 未知宝石底：两端色标（皮肤不改它，浅色 B 段也不覆盖）
  const gemStops = /--hm-gem-unknown: linear-gradient\(180deg, (#[0-9a-f]{6}), (#[0-9a-f]{6})\)/i
    .exec(tokens)
    ?.slice(1)
    .map((c) => parseColor(c)!);
  assert.ok(gemStops && gemStops.length === 2, '取不到 --hm-gem-unknown 的两端色标');

  const sheets = {
    overlay: plainRules(hostSheets('overlay')),
    main: plainRules(hostSheets('index')),
  };
  const bad: string[] = [];
  let checked = 0;
  for (const host of ['overlay', 'main'] as const) {
    const rules = sheets[host];
    for (const { preset, vars } of lightVars(host)) {
      const unders = underlays(vars);
      for (const { cls, base } of ROW_STATES.filter((s) => s.host === host)) {
        const color = cascade(
          rules,
          [
            `${LIGHT} ${cls} .name > span`,
            `${cls} .name > span`,
            `${LIGHT} ${cls} .name`,
            `${cls} .name`,
          ],
          'color',
        );
        assert.ok(color, `${host}：取不到 ${cls} 的卡名字色，扫描不作数`);
        const backing = cascade(
          rules,
          [`${LIGHT} ${cls} .name > span`, `${LIGHT} ${base} .name > span`],
          'background',
        );
        assert.ok(backing, `${host}：取不到 ${cls} 卡名的浅色底片，扫描不作数`);
        const fg = resolveColor(color.value, vars);
        const bg = resolveColor(backing.value, vars);
        for (const u of unders) {
          checked += 1;
          const ratio = contrast(fg, over(bg, u.rgb));
          if (ratio < 4.5)
            bad.push(
              `${host}/${preset} ${cls}（字 ${color.value} · 底 ${backing.value}）${u.label}：${ratio.toFixed(2)}:1`,
            );
        }
      }
      const gem = cascade(rules, GEM_TIERS[host], 'color');
      assert.ok(gem, `${host}：取不到未知宝石的字色，扫描不作数`);
      const gemFg = resolveColor(gem.value, vars);
      for (const stop of gemStops) {
        checked += 1;
        const ratio = contrast(gemFg, stop);
        if (ratio < 4.5)
          bad.push(
            `${host}/${preset} 未知宝石「?」（${gem.selector} → ${gem.value}）：${ratio.toFixed(2)}:1`,
          );
      }
    }
  }
  assert.ok(checked > 100, `只核算了 ${checked} 组，扫描不作数`);
  assert.deepEqual(bad, [], '浅色皮肤下这些行态文字读不出');
});

test('IR-H2-02：反证——行态色压回 55% 黑底片时「象牙」下确实读不出（算术锁不是空转）', () => {
  const ivory = lightVars('overlay').find((p) => p.preset === 'ivory');
  assert.ok(ivory, '预设表里没有 ivory');
  const black = resolveColor(ivory.vars['--hm-tile-text-bg']!, ivory.vars);
  assert.ok(black.a > 0.5 && black.r === 0, '浅色底片不再是黑底片，反证前提变了');
  const [nameArea] = underlays(ivory.vars);
  for (const key of ['--hm-accent-text', '--hm-text-2', '--hm-text-3']) {
    const ratio = contrast(resolveColor(ivory.vars[key]!, ivory.vars), over(black, nameArea!.rgb));
    assert.ok(ratio < 3, `${key} 压黑底片 ${ratio.toFixed(2)}:1——反证不成立`);
  }
});

interface CardRowModule {
  buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
  buildUnknownRow(rowClass: string, count: number): HTMLElement;
}

test('IR-H2-02：上面核算的选择器咬得住 shared/cardRow 造出的真实行结构', async () => {
  await withDom('<div id="host"></div>', async ({ byId }) => {
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const overlay = { rowClass: 'row', premiumNameTitle: (n: string) => n };
    const main = { rowClass: 'deck-row', premiumNameTitle: (n: string) => n };
    const host = byId('host');
    host.append(
      rows.buildCardRow(overlay, {
        cardId: 'CS2_029',
        name: '火球术',
        cost: 4,
        right: '1',
        linked: true,
      }),
      rows.buildCardRow(overlay, {
        cardId: 'CS2_023',
        name: '奥术智慧',
        cost: 3,
        right: '0',
        depleted: true,
      }),
      rows.buildUnknownRow('row', 2),
      rows.buildCardRow(main, {
        cardId: 'CS2_024',
        name: '寒冰箭',
        cost: 2,
        right: '0',
        depleted: true,
      }),
      rows.buildUnknownRow('deck-row', 1),
    );
    // `.row.known` 由对手面板在 buildCardRow 的行上追加类名（overlayOppDom 锁着），结构同 .linked
    for (const sel of [
      '.row.linked > .name > span',
      '.row.depleted > .name > span',
      '.row.unknown > .name > span',
      '.row.unknown > .gem.r-unknown',
      '.deck-row.depleted > .name > span',
      '.deck-row.unknown > .name > span',
      '.deck-row.unknown > .gem.r-unknown',
    ])
      assert.ok(host.querySelector(sel), `真实行结构里没有 ${sel}：CSS 核算锁的是空气`);
  });
});
