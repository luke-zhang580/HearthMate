/**
 * IR2-F-01：悬浮层（全屏层与独立面板窗）里画在面板面上的颜色，按**实际面板面**的明暗取。
 *
 * 默认「石板」预设 + 浅色基底（普通模式唯一的外观控件点「浅色」，或「跟随系统」+ Windows 浅色）时，
 * data-base 按主窗底色挂 light，悬浮层面板却仍是深色 overlay.surfaceRgb（15 16 22），皮肤也按面板面
 * 内联了浅色正文。于是 tokens.css B 段里不进内联表的令牌（--hm-mark 等）、以及 skinToCssVars 按主窗
 * 底色算的浮起面 --hm-base-elevated，一起落在深面板上：奥秘触发标签 1.76:1、手牌标记图标 1.5–1.8:1、
 * 工具弹层选中档 1.12:1（IR2 F 组实测）。它是 IR-H2-02-r2（象牙 + 深色基底）的镜像组合，根因相同：
 * 浅 / 深按 data-base（主窗底色）判，而不是按面板面判。
 *
 * 判据只有一个来源：宿主注入器按面板面写的 html[data-tile-tone]（shared/skin.tileSurfaceTone），
 * 与卡名底片同源，不另立第三套。这里在 happy-dom 里跑真注入器（renderer/skin.ts）+ 真卡牌行 / 奥秘行
 * 构建，按悬浮层宿主真实加载的样式表做层叠（fixtures/cssCascade），把前景与各自的底合成到黑白两端
 * 游戏画面上算比值：
 *   ① 两组验收组合（石板 + 浅色 / 石板 + 跟随系统浅色）、两组镜像（象牙 + 深色 / 跟随系统深色）与
 *      两组常规（石板深色 / 象牙浅色）：全屏层与独立窗都要求图标 ≥3:1、文字 ≥4.5:1；
 *   ② 不变量：data-tile-tone 与行内 --hm-surface-rgb 同档；不进内联表的面板令牌取面板面那一侧的
 *      A / B 段值，tokens.css 里那两块与 A / B 段逐字相同；
 *   ③ 反证：只按 data-base 取（B 段深色标记 / 浅色浮起面）时这两组确实读不出——锁的不是空转。
 *
 * 单独一个文件，不起悬浮层入口（入口是页级单例）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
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
  presetSkin,
  resolveColor,
  SKIN_SETTING_DEFAULTS,
  skinToCssVars,
  type SkinSettings,
} from '../shared/skin.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

type Rgb = NonNullable<ReturnType<typeof parseColor>>;
type Tone = 'dark' | 'light';

/** 不进皮肤内联表、画在面板面上的令牌（tokens.css 悬浮层宿主两块逐一列出的那张表） */
const PANEL_TOKENS = [
  '--hm-surface-1',
  '--hm-surface-hover',
  '--hm-surface-active',
  '--hm-surface-3',
  '--hm-scroll-thumb',
  '--hm-skel',
  '--hm-grid',
  '--hm-track',
  '--hm-on-tile-halo',
  '--hm-text-halo',
  '--hm-mark',
  '--hm-tone-resource',
  '--hm-tie',
  '--hm-tie-text',
] as const;

/** 取一条规则的声明体；找不到直接失败 */
function ruleBody(css: string, selector: string): string {
  const start = css.indexOf(selector);
  assert.ok(start >= 0, `找不到规则 ${selector}`);
  const open = css.indexOf('{', start);
  const close = css.indexOf('}', open);
  assert.ok(open > 0 && close > open, `${selector} 规则体不完整`);
  return css.slice(open + 1, close);
}

/** 规则体 → { --name: 压平空白后的值 }（去注释；prettier 折行的长值压成一行） */
function declTable(body: string): Map<string, string> {
  const flat = body
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\s+/g, ' ')
    .replace(/\( /g, '(')
    .replace(/ \)/g, ')');
  const map = new Map<string, string>();
  for (const m of flat.matchAll(/(--[a-z0-9-]+):\s*([^;]+);/g)) map.set(m[1]!, m[2]!.trim());
  return map;
}

/** 值字面量压平（与 declTable 同口径），比对用 */
const norm = (v: string): string =>
  v.replace(/\s+/g, ' ').replace(/\( /g, '(').replace(/ \)/g, ')').trim();

/** tokens.css 的 A 段（深色默认）与 B 段（html[data-base='light']） */
function tokenBlocks(): Record<'A' | 'B', Map<string, string>> {
  const css = read('src/renderer/styles/tokens.css');
  return {
    A: declTable(ruleBody(css, ':root {')),
    B: declTable(ruleBody(css, "html[data-base='light'] {")),
  };
}

/** tokens.css 悬浮层宿主按面板面切换的两块（D = 深面板、L = 浅面板） */
function overlayToneBlocks(): Record<'D' | 'L', Map<string, string>> {
  const css = read('src/renderer/styles/tokens.css');
  return {
    D: declTable(ruleBody(css, "html[data-host='overlay']:not([data-tile-tone='light']) {")),
    L: declTable(ruleBody(css, "html[data-host='overlay'][data-tile-tone='light'] {")),
  };
}

/** "r g b" 三元组 → Rgb */
function tripleOf(v: string | undefined, a = 1): Rgb {
  const [r, g, b] = (v ?? '').trim().split(/\s+/).map(Number);
  assert.ok(
    [r, g, b].every((n) => Number.isFinite(n)),
    `不是 "r g b" 三元组：${v}`,
  );
  return { r: r!, g: g!, b: b!, a };
}

/** CSS 颜色字面量 → Rgb（rgba 的空格 / 斜杠写法与 #hex 都认） */
function colorOf(value: string | undefined, what: string): Rgb {
  assert.ok(value !== undefined && value !== '', `${what}：取不到颜色`);
  const c = parseColor(value);
  assert.ok(c, `${what}：解析不了颜色 ${value}`);
  return c;
}

/** 相对亮度的明暗档（<.5 记深）：L = 对黑的比值 × .05 − .05 */
function toneOfRgb(c: Rgb): Tone {
  const lum = contrast({ ...c, a: 1 }, { r: 0, g: 0, b: 0, a: 1 }) * 0.05 - 0.05;
  return lum < 0.5 ? 'dark' : 'light';
}

const gray = (v: number): Rgb => ({ r: v, g: v, b: v, a: 1 });

interface Combo {
  title: string;
  settings: SkinSettings;
  systemLight: boolean;
  /** 前提：这一组的面板面明暗（锁的是不是验收实测的那个组合） */
  panel: Tone;
  /** 前提：这一组的主窗底色明暗（data-base） */
  base: Tone;
}

/** 画廊点预设写下的那组简单层键（appSettings.presetPatch 同口径），再按设置页切「基底」的补丁切到 next */
function picked(
  preset: 'slate' | 'ivory',
  next: 'dark' | 'light' | 'auto',
  systemLight: boolean,
): SkinSettings {
  const skin = presetSkin(preset);
  const base: SkinSettings = {
    ...SKIN_SETTING_DEFAULTS,
    skinPreset: preset,
    skinBase: skin.base,
    skinAccent: resolveColor(skin.accent.color, skin.base, SKIN_SETTING_DEFAULTS.skinAccent),
    skinBgColor: resolveColor(skin.surface.baseColor, skin.base, SKIN_SETTING_DEFAULTS.skinBgColor),
  };
  return { ...base, ...baseSwitchPatch(base, next, systemLight) };
}

const ACCEPTANCE: Combo[] = [
  {
    title: '石板 + 浅色基底',
    settings: picked('slate', 'light', false),
    systemLight: false,
    panel: 'dark',
    base: 'light',
  },
  {
    title: '石板 + 跟随系统（系统浅色）',
    settings: picked('slate', 'auto', true),
    systemLight: true,
    panel: 'dark',
    base: 'light',
  },
];

const MIRROR_AND_BASELINE: Combo[] = [
  {
    title: '象牙 + 深色基底',
    settings: picked('ivory', 'dark', false),
    systemLight: false,
    panel: 'light',
    base: 'dark',
  },
  {
    title: '象牙 + 跟随系统（系统深色）',
    settings: picked('ivory', 'auto', false),
    systemLight: false,
    panel: 'light',
    base: 'dark',
  },
  {
    title: '石板 + 深色基底',
    settings: picked('slate', 'dark', false),
    systemLight: false,
    panel: 'dark',
    base: 'dark',
  },
  {
    title: '象牙 + 浅色基底',
    settings: picked('ivory', 'light', false),
    systemLight: false,
    panel: 'light',
    base: 'light',
  },
];

interface SkinInjector {
  applySkinFromSettings(s: Record<string, unknown>): unknown;
  prefersLightScheme(): boolean;
}

interface CardRowModule {
  buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
}

interface SecretRowsModule {
  buildSecretCandidateRow(c: Record<string, unknown>, deps: Record<string, unknown>): HTMLElement;
}

interface HostReport {
  bad: string[];
  checked: number;
  /** 不变量 ② 的违例 */
  drift: string[];
}

const OVERLAY_STYLE = { rowClass: 'row', premiumNameTitle: (n: string): string => n };

/**
 * 在一个宿主里跑真注入器，造出 raw 点名的元素，返回低于门槛的组合。
 * 合成底一律自底向上：游戏画面像素（黑 / 白两端）→ 面板玻璃底（--panel-alpha，下限 .4）→ 元素自己的底。
 * 贴在卡图上的胶囊（奥秘触发标签）按卡图像素两端垫底——胶囊正下方就是全亮原画。
 */
async function probeHost(combo: Combo, host: 'overlay' | 'solo'): Promise<HostReport> {
  const env: CascadeEnv = { rules: loadRules(hostSheets('overlay')), containerWidth: 1000 };
  const blocks = tokenBlocks();
  return withDom(hostBodyHtml('overlay'), async ({ window, document, byId }) => {
    // happy-dom 缺省按浅色回答 prefers-color-scheme：钉成本组要的系统深浅色（「跟随系统」靠它落档）
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: (query: string) => ({
        matches: combo.systemLight && query.includes('light'),
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      }),
    });
    const html = document.documentElement;
    html.setAttribute('data-host', 'overlay');
    if (host === 'solo') document.body.classList.add('solo-panel');
    const skin = await importRenderer<SkinInjector>('skin.js', { fresh: true });
    assert.equal(skin.prefersLightScheme(), combo.systemLight, '系统深浅色桩没生效，扫描不作数');
    skin.applySkinFromSettings({ ...combo.settings, overlayOpacity: 0.94 });

    const tag = `${combo.title} · ${host === 'solo' ? '独立窗' : '全屏层'}`;
    const bad: string[] = [];
    const drift: string[] = [];
    let checked = 0;
    const need = (kind: 'text' | 'icon'): number => (kind === 'text' ? 4.5 : 3);
    const check = (label: string, kind: 'text' | 'icon', fg: Rgb, bg: Rgb): void => {
      checked += 1;
      const ratio = contrast(fg, bg);
      if (ratio < need(kind))
        bad.push(`${tag} ${label}：${ratio.toFixed(2)}:1（需 ≥${need(kind)}）`);
    };

    /* ---- 面板面与判据（不变量 ②） ---- */
    const panel = byId('deck-panel');
    const surfaceText = customProperty(panel, '--hm-surface-rgb', env);
    const surface = tripleOf(surfaceText);
    const panelTone = toneOfRgb(surface);
    assert.equal(
      panelTone,
      combo.panel,
      `${tag}：面板面明暗与前提不符（${surfaceText}），组合变了`,
    );
    const baseTone: Tone = html.getAttribute('data-base') === 'light' ? 'light' : 'dark';
    assert.equal(baseTone, combo.base, `${tag}：data-base 与前提不符，组合变了`);
    const tileTone: Tone = html.getAttribute('data-tile-tone') === 'light' ? 'light' : 'dark';
    if (tileTone !== panelTone)
      drift.push(`${tag}：data-tile-tone=${tileTone}，行内面板面是 ${panelTone}（${surfaceText}）`);
    const side = panelTone === 'light' ? blocks.B : blocks.A;
    for (const name of PANEL_TOKENS) {
      const got = customProperty(byId('deck-body'), name, env);
      const want = side.get(name);
      assert.ok(want, `tokens.css ${panelTone === 'light' ? 'B' : 'A'} 段缺 ${name}`);
      if (got === undefined || norm(got) !== want)
        drift.push(`${tag} ${name}=${got ?? '（未声明）'}，面板面是 ${panelTone}，应为 ${want}`);
    }

    /* ---- 面板玻璃底：--panel-alpha 走真层叠（全屏层是行内注入值，独立窗 .panel 上是 1） ---- */
    const alphaText = customProperty(panel, '--panel-alpha', env);
    const alpha = Math.max(Number(alphaText), 0.4);
    assert.ok(Number.isFinite(alpha), `${tag}：--panel-alpha 取不到（${alphaText}）`);
    const glass = (px: number): Rgb => over({ ...surface, a: alpha }, gray(px));

    /* ① 奥秘触发标签（普通模式贴屏浮窗；专家模式面板里的奥秘助手同一行构建） */
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const secretRows = await importRenderer<SecretRowsModule>('overlayConstructed/secretRows.js');
    const list = document.createElement('div');
    list.className = 'secret-cands-list';
    byId('secret-cands').append(list);
    const secret = secretRows.buildSecretCandidateRow(
      {
        cardId: 'EX1_130',
        name: '崇高牺牲',
        cost: 1,
        possible: true,
        triggers: ['ATTACK_HERO', 'MINION_PLAYED'],
      },
      { mkRow: (o: Record<string, unknown>) => rows.buildCardRow(OVERLAY_STYLE, o) },
    );
    list.append(secret);
    const trig = secret.querySelector('.secret-trig:not(.cond):not(.manual)');
    assert.ok(trig, '奥秘行没有触发标签，结构变了');
    const trigFg = colorOf(inheritedValue(trig, 'color', env), '奥秘触发标签字色');
    const trigChip = colorOf(usedValue(trig, 'background', env), '奥秘触发标签底');
    for (const art of [0, 255])
      check(`奥秘触发标签（卡图 ${art}）`, 'text', trigFg, over(trigChip, gray(art)));

    /* ② 对手手牌标记胶囊的来源 / 增益图标（贴在游戏画面上，胶囊底 .9 面色） */
    const chips = byId('opp-hand-markers-chips');
    chips.innerHTML =
      '<div class="ohm-chip known"><span class="ohm-turn">T2</span>' +
      '<span class="ohm-src"><span class="ic"></span></span>' +
      '<span class="ohm-src ohm-prep"><span class="ic"></span></span>' +
      '<span class="ohm-gem">2</span>' +
      '<span class="ohm-buff"><span class="ic"></span><span>1</span></span></div>';
    const chip = chips.querySelector('.ohm-chip');
    assert.ok(chip, '标记胶囊没建出来');
    const chipBg = colorOf(usedValue(chip, 'background', env), '标记胶囊底');
    for (const [sel, label, kind] of [
      ['.ohm-src', '标记来源图标', 'icon'],
      ['.ohm-prep', '标记预备图标', 'icon'],
      ['.ohm-buff', '标记增益图标', 'icon'],
      ['.ohm-turn', '标记入手回合', 'text'],
    ] as const) {
      const el: Element | null = chip.querySelector(sel);
      assert.ok(el, `标记胶囊里没有 ${sel}`);
      const fg = colorOf(inheritedValue(el, 'color', env), label);
      for (const px of [0, 255]) check(`${label}（画面 ${px}）`, kind, fg, over(chipBg, gray(px)));
    }

    /* ③ 对手面板「身份未知」行的标记图标（无卡图：压在行底 + 面板玻璃底上） */
    const unknown = rows.buildCardRow(OVERLAY_STYLE, {
      cost: 0,
      name: '未知手牌',
      right: 'T3',
      marks: [{ id: 'i-hourglass' }, { id: 'i-gift' }],
    });
    unknown.classList.add('unknown');
    byId('opp-body').append(unknown);
    const marks = unknown.querySelector('.marks');
    assert.ok(marks, '身份未知行没有 marks 槽，结构变了');
    const markFg = colorOf(inheritedValue(marks, 'color', env), '身份未知行标记');
    const rowRgb = tripleOf(customProperty(unknown, '--hm-row-rgb', env));
    // 行底联动公式（tokens.css `--hm-row-bg`，tokens.test 锁着字面）：.55 + .45 × 面板不透明度
    const rowBg = (px: number): Rgb => over({ ...rowRgb, a: 0.55 + 0.45 * alpha }, glass(px));
    for (const px of [0, 255]) check(`身份未知行标记图标（画面 ${px}）`, 'icon', markFg, rowBg(px));

    /* ④ 工具条「调整」弹层：当前档（浮起面）与其余档（凹槽） */
    const pop = byId('deck-tools-pop');
    pop.innerHTML =
      '<div class="trow"><span>缩放</span><span class="steps">' +
      '<span>90</span><span class="on">100</span><span>110</span></span></div>';
    const on = pop.querySelector('.steps > span.on');
    const off = pop.querySelector('.steps > span:not(.on)');
    const steps = pop.querySelector('.steps');
    assert.ok(on && off && steps, '弹层档位结构没建出来');
    check(
      '工具弹层选中档',
      'text',
      colorOf(inheritedValue(on, 'color', env), '选中档字色'),
      colorOf(usedValue(on, 'background', env), '选中档底'),
    );
    const popBg = colorOf(usedValue(pop, 'background', env), '弹层底');
    const groove = colorOf(usedValue(steps, 'background', env), '档位凹槽底');
    const offFg = colorOf(inheritedValue(off, 'color', env), '其余档字色');
    for (const px of [0, 255])
      check(`工具弹层其余档（画面 ${px}）`, 'text', offFg, over(groove, over(popBg, glass(px))));

    /* ⑤ 布局校准层的避让区标签（贴在游戏画面上，底是浮起面） */
    byId('calib-zones').innerHTML =
      '<div class="calib-zone" data-zone="endTurn"><span class="calib-zone-label">结束回合</span></div>';
    const calib = document.querySelector('.calib-zone-label');
    assert.ok(calib, '校准标签没建出来');
    check(
      '校准避让区标签',
      'text',
      colorOf(inheritedValue(calib, 'color', env), '校准标签字色'),
      colorOf(usedValue(calib, 'background', env), '校准标签底'),
    );

    /* ⑥ 面板头部法伤胶囊的资源色图标（--hm-tone-resource，同一 B 段顺查） */
    byId('deck-hp').innerHTML = '<span class="hud-pill spell"><span class="ic"></span>2</span>';
    const pill = document.querySelector('.hud-pill.spell');
    const pillIc = document.querySelector('.hud-pill.spell .ic');
    assert.ok(pill && pillIc, '法伤胶囊没建出来');
    const pillBg = colorOf(usedValue(pill, 'background', env), '胶囊底');
    const resFg = colorOf(inheritedValue(pillIc, 'color', env), '资源色图标');
    for (const px of [0, 255])
      check(`法伤胶囊资源图标（画面 ${px}）`, 'icon', resFg, over(pillBg, glass(px)));

    /* ⑦ 三选一舞台的原因胶囊：浮起面在舞台里恒取舞台深底（本修把浮起面改按面板面后不许把它带浅） */
    byId('arena-draft-options').innerHTML =
      '<div class="arena-draft-miss" role="status"><span>数据不足</span></div>';
    const miss = document.querySelector('.arena-draft-miss');
    assert.ok(miss, '原因胶囊没建出来');
    const missFg = colorOf(inheritedValue(miss, 'color', env), '原因胶囊字色');
    const missBg = colorOf(usedValue(miss, 'background', env), '原因胶囊底');
    for (const px of [0, 255])
      check(`舞台原因胶囊（画面 ${px}）`, 'text', missFg, over(missBg, gray(px)));

    return { bad, checked, drift };
  });
}

async function runCombos(combos: readonly Combo[]): Promise<HostReport> {
  const out: HostReport = { bad: [], checked: 0, drift: [] };
  for (const combo of combos) {
    for (const host of ['overlay', 'solo'] as const) {
      const r = await probeHost(combo, host);
      out.bad.push(...r.bad);
      out.drift.push(...r.drift);
      out.checked += r.checked;
    }
  }
  return out;
}

for (const combo of ACCEPTANCE) {
  test(`IR2-F-01：${combo.title}——奥秘触发标签、手牌标记图标、工具弹层选中档等在深面板上读得出（全屏层与独立窗）`, async () => {
    const r = await runCombos([combo]);
    assert.ok(r.checked >= 40, `只核算了 ${r.checked} 组，扫描不作数`);
    assert.deepEqual(r.bad, [], `${combo.title}：这些元素读不出`);
    assert.deepEqual(r.drift, [], `${combo.title}：面板令牌没有按面板面取`);
  });
}

test('IR2-F-01：镜像与常规组合不回退——象牙 + 深色 / 跟随系统深色、石板深色、象牙浅色同一套门槛', async () => {
  const r = await runCombos(MIRROR_AND_BASELINE);
  assert.ok(r.checked >= 80, `只核算了 ${r.checked} 组，扫描不作数`);
  assert.deepEqual(r.bad, [], '这些元素读不出');
  assert.deepEqual(r.drift, [], '面板令牌没有按面板面取');
});

test('IR2-F-01：悬浮层宿主两块面板令牌与 A / B 段逐字相同，且判据只认 data-tile-tone', () => {
  const blocks = { ...tokenBlocks(), ...overlayToneBlocks() };
  for (const name of PANEL_TOKENS) {
    assert.equal(blocks.D.get(name), blocks.A.get(name), `深面板块的 ${name} 与 A 段不一致`);
    assert.equal(blocks.L.get(name), blocks.B.get(name), `浅面板块的 ${name} 与 B 段不一致`);
  }
  // 两块只列不进内联表的令牌：内联表里的键写在这里也会被 <html> 行内值压过，写了就是误导
  for (const block of [blocks.D, blocks.L])
    for (const key of block.keys())
      assert.ok(
        (PANEL_TOKENS as readonly string[]).includes(key),
        `悬浮层面板块多了 ${key}（它要么进内联表，要么该补进 PANEL_TOKENS）`,
      );
  // B 段里不进内联表的令牌必须全部在表里：漏一个，石板 + 浅色下它就又按主窗底色落到深面板上。
  // 注入表的键集合与预设 / 基底无关，石板深色即可
  const inline = new Set(
    Object.keys(skinToCssVars(deriveSimple(SKIN_SETTING_DEFAULTS), 'overlay', {})),
  );
  const missing = [...blocks.B.keys()].filter(
    (k) => !inline.has(k) && !(PANEL_TOKENS as readonly string[]).includes(k),
  );
  assert.deepEqual(missing, [], 'B 段这些令牌既不进内联表、也不在悬浮层面板块里');
});

test('IR2-F-01：反证——只按 data-base 取值时，石板 + 浅色下深色标记与浅色浮起面确实读不出', () => {
  const blocks = tokenBlocks();
  const settings = ACCEPTANCE[0]!.settings;
  const vars = skinToCssVars(deriveSimple(settings), 'overlay', {});
  const face = tripleOf(vars['--hm-surface-rgb']);
  assert.equal(toneOfRgb(face), 'dark', '反证前提：石板 + 浅色的面板面应是深色');
  // B 段的深色标记压深面板（旧行为：data-base=light 时整块 B 段生效）
  const markB = colorOf(blocks.B.get('--hm-mark'), 'B 段 --hm-mark');
  assert.ok(
    contrast(markB, face) < 3,
    `B 段 --hm-mark 压深面板 ${contrast(markB, face).toFixed(2)}:1——反证不成立`,
  );
  // 主窗底色那一侧的浮起面（旧行为：按 surfBase 取 #fff）压按面板面取的浅色正文
  const elevatedMain = colorOf(
    skinToCssVars(deriveSimple(settings), 'main', {})['--hm-base-elevated'],
    '主窗浮起面',
  );
  const text = colorOf(vars['--hm-text'], '悬浮层正文');
  assert.ok(contrast(text, elevatedMain) < 1.5, '主窗浮起面压悬浮层正文居然读得出——反证不成立');
  // 修后：悬浮层的浮起面按面板面取，与主窗那一侧不同档
  assert.equal(toneOfRgb(colorOf(vars['--hm-base-elevated'], '悬浮层浮起面')), 'dark');
  assert.ok(contrast(text, colorOf(vars['--hm-base-elevated'], '悬浮层浮起面')) >= 4.5);
});
