/**
 * 皮肤系统校验器与 token 注入器（FINAL-SPEC v1.1 §7）的回归锁。
 *
 * 覆盖规范 §7.5「测试」一条点名的全部场景：
 *   `{}` 合法、缺键回默认、未知键忽略、颜色白名单拒绝 url()、maskBg alpha 拒绝、
 *   schemaVersion 拒绝、对比度兜底、hue 守卫、浅色 alpha 钳 .55。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ACCENT_POINTS,
  CLASS_COLORS,
  DEFAULT_SKIN,
  MAX_SKIN_JSON_BYTES,
  PRESET_IDS,
  SEMANTIC_SCHEMES,
  SKIN_SCHEMA_VERSION,
  WARN_AMBER_FALLBACK,
  classColor,
  clampPanelAlpha,
  contrast,
  deriveSimple,
  hueTooClose,
  isColor,
  parseColor,
  parseRgbTriple,
  presetSkin,
  resolveColor,
  resolveSkinBase,
  skinToCssVars,
  utf8Bytes,
  validateSkin,
} from '../shared/skin.js';
import type { SkinSettings } from '../shared/skin.js';

const simple = (patch: Partial<SkinSettings> = {}): SkinSettings => ({
  skinPreset: 'slate',
  skinBase: 'dark',
  skinBgMode: 'color',
  skinBgColor: '#151517',
  skinBgImage: '',
  skinBgMask: 0.55,
  skinBgBlur: 6,
  skinBgFit: 'cover',
  skinAccent: '#3b8de0',
  skinClassScheme: 'wow',
  skinSemanticScheme: 'default',
  skinAdvancedJson: '{}',
  ...patch,
});

/* ───────────────────────── 颜色白名单（§7.2 B 规则） ───────────────────────── */

test('颜色白名单：只接受 #rgb / #rrggbb / #rrggbbaa / rgb() / rgba()', () => {
  for (const good of [
    '#fff',
    '#ffffff',
    '#ffffffcc',
    'rgb(1,2,3)',
    'rgba(1,2,3,.5)',
    'rgb(1 2 3 / 50%)',
  ])
    assert.equal(isColor(good), true, good);
  // 防 JSON 注入 CSS：url() / var() / calc() / 分号 / 注释一律拒绝
  for (const bad of [
    'url(http://x/a.png)',
    'var(--hm-accent)',
    'calc(1px)',
    '#fff; background: url(x)',
    'expression(alert(1))',
    '/*x*/#fff',
    'red',
    '#ff',
    '',
    null,
    42,
  ])
    assert.equal(isColor(bad), false, String(bad));
});

test('颜色解析：短写展开、alpha 归一、rgb 三元组只接受三个 0–255 整数', () => {
  assert.deepEqual(parseColor('#abc'), { r: 0xaa, g: 0xbb, b: 0xcc, a: 1 });
  assert.equal(parseColor('#ffffff80')?.a.toFixed(2), '0.50');
  assert.equal(parseRgbTriple('21 21 23'), '21 21 23');
  assert.equal(parseRgbTriple(' 0   0  0 '), '0 0 0');
  for (const bad of ['21 21', '21 21 256', '21 21 -1', '21.5 21 23', 'a b c', 21])
    assert.equal(parseRgbTriple(bad), undefined, String(bad));
});

test('utf8Bytes 与 Buffer.byteLength 同口径（shared 层不能用 Buffer）', () => {
  for (const s of ['', 'abc', '中文汉字', '🎴🃏', 'mixed 混合 🎴'])
    assert.equal(utf8Bytes(s), Buffer.byteLength(s, 'utf8'), JSON.stringify(s));
});

/* ───────────────────────── validateSkin 基本契约 ───────────────────────── */

test('validateSkin：`{}` 合法，且逐字回默认皮肤', () => {
  const r = validateSkin('{}');
  assert.equal(r.ok, true);
  assert.deepEqual(r.errors, []);
  assert.equal(r.skin.base, DEFAULT_SKIN.base);
  assert.equal(r.skin.surface.surfaceRgb, DEFAULT_SKIN.surface.surfaceRgb);
  assert.equal(r.skin.semantic.semanticScheme, 'default');
  // 空串与空白串等价于 {}
  assert.equal(validateSkin('').ok, true);
  assert.equal(validateSkin('   ').ok, true);
  assert.equal(validateSkin({}).ok, true);
});

test('validateSkin：缺键回默认，只覆盖写了的那几个', () => {
  const r = validateSkin({ surface: { baseColor: '#101010' } });
  assert.equal(r.ok, true);
  assert.equal(r.skin.surface.baseColor, '#101010');
  assert.deepEqual(r.skin.surface.sidebarColor, DEFAULT_SKIN.surface.sidebarColor);
  assert.equal(r.skin.overlay.rowRgb, DEFAULT_SKIN.overlay.rowRgb);
});

test('validateSkin：未知键忽略并计数（不报错）', () => {
  const r = validateSkin({ surface: { baseColor: '#101010', nope: 1 }, alien: { a: 1, b: 2 } });
  assert.equal(r.ok, true);
  // 未知子树只计一次（不下钻），所以 `nope` + `alien` = 2
  assert.equal(r.unknownKeys, 2);
  assert.ok(r.warnings.some((w) => w.includes('未知键')));
});

test('validateSkin：非法颜色进 errors 且不落值', () => {
  const r = validateSkin({ surface: { baseColor: 'url(http://evil/x.png)' } });
  assert.equal(r.ok, false);
  assert.ok(r.errors.some((e) => e.includes('surface.baseColor')));
  assert.deepEqual(
    r.skin.surface.baseColor,
    DEFAULT_SKIN.surface.baseColor,
    '非法值不得落到 skin 上',
  );
});

test('validateSkin：schemaVersion 高于当前 → 整份拒绝', () => {
  const r = validateSkin({
    schemaVersion: SKIN_SCHEMA_VERSION + 1,
    surface: { baseColor: '#101010' },
  });
  assert.equal(r.ok, false);
  assert.ok(r.errors.some((e) => e.includes('schemaVersion')));
  assert.deepEqual(
    r.skin.surface.baseColor,
    DEFAULT_SKIN.surface.baseColor,
    '拒绝时沿用上次生效的皮肤',
  );
  // 非整数 / <1 同样拒绝
  assert.equal(validateSkin({ schemaVersion: 0 }).ok, false);
  assert.equal(validateSkin({ schemaVersion: 1.5 }).ok, false);
  assert.equal(validateSkin({ schemaVersion: '1' }).ok, false);
  // 等于当前版本正常
  assert.equal(validateSkin({ schemaVersion: SKIN_SCHEMA_VERSION }).ok, true);
});

test('validateSkin：主播遮罩 maskBg 必须完全不透明（§3.9 硬拒绝）', () => {
  assert.equal(validateSkin({ overlay: { maskBg: '#1a1c22' } }).ok, true);
  const r = validateSkin({ overlay: { maskBg: 'rgba(26,28,34,.5)' } });
  assert.equal(r.ok, false);
  assert.ok(r.errors.some((e) => e.includes('maskBg')));
  assert.equal(validateSkin({ overlay: { maskBg: '#1a1c2280' } }).ok, false);
});

test('validateSkin：glassMinAlpha 不是可配置键，只给 warn', () => {
  const r = validateSkin({ overlay: { glassMinAlpha: 0 } });
  assert.equal(r.ok, true, '未知键不该让整份失败');
  assert.ok(r.warnings.some((w) => w.includes('glassMinAlpha')));
});

test('validateSkin：图片来源三种形式之外一律拒绝', () => {
  assert.equal(validateSkin({ surface: { image: { src: 'asset:texture-1.jpg' } } }).ok, true);
  assert.equal(
    validateSkin({
      surface: { image: { src: 'file:///home/u/.config/HearthMate/skins/current/bg.jpg' } },
    }).ok,
    true,
  );
  for (const bad of [
    'https://evil/x.png',
    'file:///etc/passwd',
    'file:///home/u/skins/../../etc/shadow',
    'asset:../../etc/passwd',
  ]) {
    const r = validateSkin({ surface: { image: { src: bad } } });
    assert.equal(r.ok, false, bad);
  }
  // data: 允许但 ≤48KB
  const small = `data:image/png;base64,${'A'.repeat(100)}`;
  assert.equal(validateSkin({ surface: { image: { src: small } } }).ok, true);
  const huge = `data:image/png;base64,${'A'.repeat(49 * 1024)}`;
  assert.equal(validateSkin({ surface: { image: { src: huge } } }).ok, false);
});

test('validateSkin：底图色罩钳进 .3–.9（三处同值）', () => {
  assert.equal(validateSkin({ surface: { image: { mask: 0.1 } } }).skin.surface.image.mask, 0.3);
  assert.equal(validateSkin({ surface: { image: { mask: 2 } } }).skin.surface.image.mask, 0.9);
  assert.equal(validateSkin({ surface: { image: { blur: 999 } } }).skin.surface.image.blur, 20);
});

test('validateSkin：v1 语义层只接受两个枚举，颜色键忽略并 warn', () => {
  const r = validateSkin({
    semantic: {
      classScheme: 'frame',
      semanticScheme: 'tritanopia',
      classColors: { MAGE: '#fff' },
      rarity: {},
    },
  });
  assert.equal(r.ok, true);
  assert.equal(r.skin.semantic.classScheme, 'frame');
  assert.equal(r.skin.semantic.semanticScheme, 'tritanopia');
  assert.ok(r.warnings.some((w) => w.includes('v1 语义层只接受 scheme')));
  // 非法枚举值忽略 + warn，不报错
  const bad = validateSkin({ semantic: { classScheme: 'rainbow', semanticScheme: 'nope' } });
  assert.equal(bad.ok, true);
  assert.equal(bad.skin.semantic.classScheme, 'wow');
  assert.equal(bad.skin.semantic.semanticScheme, 'default');
});

test('validateSkin：motion.reduce 只能加严', () => {
  assert.equal(validateSkin({ motion: { reduce: true } }).skin.motion.reduce, true);
  const strict = { ...DEFAULT_SKIN, motion: { ...DEFAULT_SKIN.motion, reduce: true } };
  const r = validateSkin({ motion: { reduce: false } }, strict);
  assert.equal(r.skin.motion.reduce, true, 'true → false 不生效');
  assert.ok(r.warnings.some((w) => w.includes('只能加严')));
});

test('validateSkin：超 64KB 与坏 JSON 直接失败', () => {
  const huge = JSON.stringify({ description: 'x'.repeat(MAX_SKIN_JSON_BYTES) });
  assert.equal(validateSkin(huge).ok, false);
  assert.equal(validateSkin('{ not json').ok, false);
  assert.equal(validateSkin('[]').ok, false, '顶层数组不是皮肤对象');
  assert.equal(validateSkin('"str"').ok, false);
});

/* ───────────────────────── 对比度兜底与 hue 守卫 ───────────────────────── */

test('对比度兜底：<3:1 先同色相提亮，仍不足回默认并 warn', () => {
  // 深底上写一个几乎同色的文字：必须被提亮到 ≥3:1
  const warnings: string[] = [];
  const vars = skinToCssVars(validateSkin({ text: { primary: '#1a1a1c' } }).skin, 'main', {
    warnings,
  });
  const text = parseColor(vars['--hm-text']!)!;
  const bg = parseColor(vars['--hm-base']!)!;
  assert.ok(contrast(text, bg) >= 3, `提亮后应 ≥3:1，实际 ${contrast(text, bg).toFixed(2)}`);
  assert.ok(warnings.some((w) => w.includes('自动提亮') || w.includes('已回退')));
});

test('hue 守卫定义：<30° 算近，但「≥15° 且明度差 ≥.3」豁免', () => {
  const a = parseColor('#3b8de0')!;
  assert.equal(hueTooClose(a, parseColor('#3b8de0')!), true, '同色必然近');
  assert.equal(hueTooClose(a, parseColor('#6fb07a')!), false, '蓝对绿 80° 不近');
  // 同色相但明度差足够 → 豁免不适用（色相差 0 <15°），仍算近
  assert.equal(hueTooClose(parseColor('#0a2a4a')!, parseColor('#9ccbf5')!), true);
});

test('hue 守卫：accent 落进琥珀区时改 warn，不动 accent（§2.1.3 处理分支一）', () => {
  const warnings: string[] = [];
  const skin = deriveSimple(simple({ skinAccent: '#e0a13a' }));
  const vars = skinToCssVars(skin, 'main', { warnings });
  assert.equal(vars['--hm-accent'], '#e0a13a', 'accent 不被吸附');
  assert.equal(vars['--hm-warn'], WARN_AMBER_FALLBACK);
  assert.ok(warnings.some((w) => w.includes('琥珀')));
});

test('hue 守卫：accent 与 ok / err / sample 过近时吸附到预校验色点（分支二）', () => {
  const warnings: string[] = [];
  // 紫灰 sample #9a8fb0 附近的紫
  const vars = skinToCssVars(deriveSimple(simple({ skinAccent: '#9a7fd0' })), 'main', { warnings });
  assert.notEqual(vars['--hm-accent'], '#9a7fd0');
  assert.ok(
    (ACCENT_POINTS as readonly string[]).includes(vars['--hm-accent']!),
    `应吸附到预校验色点，实际 ${vars['--hm-accent']}`,
  );
  assert.ok(warnings.some((w) => w.includes('过近')));
});

/* ───────────────────────── 注入表 ───────────────────────── */

test('skinToCssVars：只写 --hm-*，绝不写旧名（旧名由 tokens.css C 段派生）', () => {
  const vars = skinToCssVars(DEFAULT_SKIN, 'main');
  for (const key of Object.keys(vars)) assert.match(key, /^--hm-/, key);
  // 只列仍在声明的旧名：零引用的别名（--bg / --hm-label / --hm-green …）已于
  // 2026-09-19 按用户裁决删除，由 tokens.test.ts 的「被删名字零残留」那条兜底
  for (const legacy of [
    '--surface',
    '--surface-hover',
    '--accent',
    '--green',
    '--radius',
    '--radius-sm',
    '--border',
    '--text',
  ])
    assert.equal(vars[legacy], undefined, legacy);
});

test('skinToCssVars：主窗与悬浮层取不同的 surfaceRgb（§7.5 映射）', () => {
  assert.equal(skinToCssVars(DEFAULT_SKIN, 'main')['--hm-surface-rgb'], '21 21 23');
  assert.equal(skinToCssVars(DEFAULT_SKIN, 'overlay')['--hm-surface-rgb'], '15 16 22');
  assert.equal(skinToCssVars(DEFAULT_SKIN, 'solo')['--hm-surface-rgb'], '15 16 22');
});

test('skinToCssVars：六态齐全且各带 -soft / -line / -text 派生', () => {
  const vars = skinToCssVars(DEFAULT_SKIN, 'main');
  for (const name of ['ok', 'warn', 'err', 'info', 'sample', 'unknown']) {
    assert.ok(vars[`--hm-${name}`], `缺 --hm-${name}`);
    assert.match(vars[`--hm-${name}-soft`]!, /color-mix\(in srgb, .* 14%, transparent\)/);
    assert.match(vars[`--hm-${name}-line`]!, /color-mix\(in srgb, .* 45%, transparent\)/);
    assert.ok(isColor(vars[`--hm-${name}-text`]!), `--hm-${name}-text 必须是合法颜色`);
  }
  assert.equal(vars['--hm-info'], vars['--hm-accent'], 'info 缺省与 accent 同值（但是独立 token）');
});

test('skinToCssVars：色盲方案强制换 ok / err / sample，high-contrast 与 deuteranopia 另换 warn', () => {
  for (const scheme of ['deuteranopia', 'tritanopia', 'high-contrast'] as const) {
    const vars = skinToCssVars(deriveSimple(simple({ skinSemanticScheme: scheme })), 'main');
    const table = SEMANTIC_SCHEMES[scheme];
    assert.equal(vars['--hm-ok'], table.ok, scheme);
    assert.equal(vars['--hm-err'], table.err, scheme);
    assert.equal(vars['--hm-sample'], table.sample, scheme);
    if (table.warn) assert.equal(vars['--hm-warn'], table.warn, `${scheme} 的 warn 例外`);
  }
});

test('skinToCssVars：底图 url() 只吐我们自己产出的三种前缀，且不可越出 url()', () => {
  const withImg = validateSkin({
    surface: { image: { src: 'asset:texture-1.jpg', fit: 'tile' } },
  }).skin;
  const vars = skinToCssVars(withImg, 'main');
  assert.equal(vars['--hm-panel-image'], 'url("asset:texture-1.jpg")');
  assert.equal(
    vars['--hm-panel-size'],
    'auto',
    'tile 不是合法的 background-size 关键字，落成 auto',
  );
  assert.equal(skinToCssVars(DEFAULT_SKIN, 'main')['--hm-panel-image'], 'none');
});

test('skinToCssVars：motion.reduce 把动效时长清零', () => {
  const vars = skinToCssVars(validateSkin({ motion: { reduce: true } }).skin, 'main');
  assert.equal(vars['--hm-motion-fast'], '0ms');
  assert.equal(vars['--hm-motion-base'], '0ms');
  assert.equal(vars['--hm-motion-enter'], '0ms');
});

/* ───────────────────────── 简单层 / 预设 / 浅色 ───────────────────────── */

test('resolveSkinBase：auto 按系统偏好落档，其余原样且幂等（U10）', () => {
  assert.equal(resolveSkinBase('auto', true), 'light');
  assert.equal(resolveSkinBase('auto', false), 'dark');
  assert.equal(resolveSkinBase('dark', true), 'dark', '显式档位不受系统偏好影响');
  assert.equal(resolveSkinBase('light', false), 'light');
  // 幂等：渲染层会在 skinInput 与注入点各解析一次
  assert.equal(resolveSkinBase(resolveSkinBase('auto', true), false), 'light');
});

test('deriveSimple：skinBase=auto 时基底由 prefersLight 决定，缺省按深色', () => {
  assert.equal(deriveSimple(simple({ skinBase: 'auto' }), true).base, 'light');
  assert.equal(deriveSimple(simple({ skinBase: 'auto' }), false).base, 'dark');
  // 主进程与纯函数测试读不到系统偏好，缺省必须是确定值
  assert.equal(deriveSimple(simple({ skinBase: 'auto' })).base, 'dark');
  // 显式档位不吃 prefersLight
  assert.equal(deriveSimple(simple({ skinBase: 'light' }), false).base, 'light');
  assert.equal(deriveSimple(simple({ skinBase: 'dark' }), true).base, 'dark');
});

test('deriveSimple：纯色模式清空底图，图片模式两个宿主同图', () => {
  assert.equal(deriveSimple(simple()).surface.image.src, '');
  const img = deriveSimple(
    simple({
      skinBgMode: 'image',
      skinBgImage: 'asset:texture-1.jpg',
      skinBgMask: 0.7,
      skinBgBlur: 9,
    }),
  );
  assert.equal(img.surface.image.src, 'asset:texture-1.jpg');
  assert.equal(img.overlay.image.src, 'asset:texture-1.jpg');
  assert.equal(img.surface.image.mask, 0.7);
  assert.equal(img.surface.image.blur, 9);
  // 越界钳进 .3–.9 / 0–20
  assert.equal(
    deriveSimple(simple({ skinBgMode: 'image', skinBgImage: 'a', skinBgMask: 0.1 })).surface.image
      .mask,
    0.3,
  );
});

test('九个内置预设都能产出完整 token 表，且 name 与 id 一致', () => {
  assert.equal(PRESET_IDS.length, 9);
  for (const id of PRESET_IDS) {
    const skin = presetSkin(id);
    assert.equal(skin.name, id, id);
    const vars = skinToCssVars(skin, 'main');
    for (const key of [
      '--hm-base',
      '--hm-text',
      '--hm-accent',
      '--hm-ok',
      '--hm-err',
      '--hm-surface-rgb',
    ])
      assert.ok(vars[key], `${id} 缺 ${key}`);
  }
  // 未知 id 回默认
  assert.equal(presetSkin('nope').name, DEFAULT_SKIN.name);
});

test('象牙（浅色）：base=light，成对颜色取 light 支，gem 走四向描边、tile 文字有底衬', () => {
  const skin = presetSkin('ivory');
  assert.equal(skin.base, 'light');
  const vars = skinToCssVars(skin, 'overlay');
  assert.equal(vars['--hm-text-shadow'], 'none');
  assert.match(vars['--hm-gem-text-shadow']!, /#3a3a3c/);
  assert.equal(vars['--hm-tile-text-bg'], 'rgba(0,0,0,.55)');
  assert.equal(vars['--hm-surface-rgb'], '244 244 248');
  assert.equal(resolveColor(DEFAULT_SKIN.text.primary, 'light', ''), '#1c1c1e');
});

test('局内 alpha 钳制：浅色 ≥.55、高对比 ≥.7、主播干净固定 1，CSS 下限仍是字面 .4', () => {
  assert.equal(clampPanelAlpha(0.4, 'ivory', 'light'), 0.55);
  assert.equal(clampPanelAlpha(0.9, 'ivory', 'light'), 0.9);
  assert.equal(clampPanelAlpha(0.4, 'high-contrast', 'dark'), 0.7);
  assert.equal(clampPanelAlpha(0.4, 'streamer', 'dark'), 1);
  assert.equal(clampPanelAlpha(1, 'streamer', 'dark'), 1);
  assert.equal(clampPanelAlpha(0.5, 'slate', 'dark'), 0.5, '深色默认只受 CSS 的 .4 下限约束');
  assert.equal(
    clampPanelAlpha(Number.NaN, 'slate', 'dark'),
    0.86,
    '非有限值回默认 .86，而不是掉到下限',
  );

  // CSS 侧自证：tokens.css 与 overlay.css 的 --hm-glass 必须留字面 .4（§3.9 / §5.2）
  const fs = require('node:fs') as typeof import('node:fs');
  const path = require('node:path') as typeof import('node:path');
  const root = path.resolve(__dirname, '../..');
  for (const rel of ['src/renderer/styles/tokens.css', 'src/renderer/styles/overlay.css']) {
    const css = fs.readFileSync(path.join(root, rel), 'utf8');
    const line = css.split('\n').find((l) => l.includes('--hm-glass:'));
    assert.ok(line, `${rel} 缺 --hm-glass 声明`);
    assert.match(
      line,
      /max\(var\(--panel-alpha[^)]*\),\s*0?\.4\)/,
      `${rel} 的 --hm-glass 下限必须是字面 .4`,
    );
  }
});

/* ───────────────────────── 职业色 ───────────────────────── */

test('职业色两表齐全；浅色基底只深化 wow 表的五个职业', () => {
  const klasses = [
    'MAGE',
    'HUNTER',
    'PALADIN',
    'WARRIOR',
    'DRUID',
    'PRIEST',
    'ROGUE',
    'SHAMAN',
    'WARLOCK',
    'DEMONHUNTER',
    'DEATHKNIGHT',
    'NEUTRAL',
  ];
  for (const scheme of ['wow', 'frame'] as const)
    for (const k of klasses) assert.ok(CLASS_COLORS[scheme][k], `${scheme}/${k}`);
  assert.equal(classColor('MAGE', 'wow', 'dark'), '#69ccf0');
  assert.equal(classColor('MAGE', 'wow', 'light'), '#2f8fc4');
  assert.equal(classColor('MAGE', 'frame', 'light'), '#4f8fd6', 'frame 表不做浅色深化');
  assert.equal(classColor('WARRIOR', 'wow', 'light'), '#c79c6e', '未列入深化表的保持原值');
  assert.equal(classColor('', 'wow', 'dark'), CLASS_COLORS.wow.NEUTRAL);
  assert.equal(classColor('NOT_A_CLASS', 'wow', 'dark'), CLASS_COLORS.wow.NEUTRAL);
});

/* ────────── 文字必须相对**真实底色**可读（真机：浅色模式下菜单全不见了） ────────── */

/** sRGB 相对亮度 / 对比度：独立实现，不复用被测模块里的那份 */
function contrastRatio(fg: string, bg: string): number | null {
  const lin = (c: number): number => {
    const x = c / 255;
    return x <= 0.03928 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
  };
  const lum = (rgb: number[]): number =>
    0.2126 * lin(rgb[0]!) + 0.7152 * lin(rgb[1]!) + 0.0722 * lin(rgb[2]!);
  const parse = (s: string): { rgb: number[]; a: number } | null => {
    const v = s.trim();
    if (v.startsWith('#')) {
      const h = v.slice(1);
      if (h.length !== 6) return null;
      return { rgb: [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)), a: 1 };
    }
    const m = /rgba?\(([^)]+)\)/.exec(v);
    if (!m) return null;
    const p = m[1]!.split(',').map((x) => parseFloat(x.trim()));
    return { rgb: [p[0]!, p[1]!, p[2]!], a: p[3] === undefined ? 1 : p[3]! };
  };
  const f = parse(fg);
  const b = parse(bg);
  if (!f || !b) return null;
  // 半透明文字先合成到底色上再比
  const flat = f.rgb.map((c, i) => c * f.a + b.rgb[i]! * (1 - f.a));
  const l1 = lum(flat);
  const l2 = lum(b.rgb);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

test('三个文字令牌对真实底色都 ≥3:1 —— 基底与自定义背景可以不同向', () => {
  // 报障路径：skinBgColor 默认就是深色 #151517、skinBgMode 默认就是 'color'，
  // 于是「基底 = 浅色」这条常规路径会得到深底 + 浅色调色板文字。
  // 修复前这一格是 text 1.07 / text-2 1.04 / text-3 1.04 —— 与背景同色，整屏文字消失。
  const cases: { label: string; patch: Partial<SkinSettings> }[] = [];
  for (const preset of PRESET_IDS) {
    if (preset === 'photo') continue; // 图片预设的底色由底图决定，不在本条覆盖面内
    for (const skinBase of ['dark', 'light'] as const) {
      for (const skinBgColor of ['#151517', '#f2f2f5']) {
        cases.push({
          label: `${preset} / ${skinBase} / ${skinBgColor}`,
          patch: { skinPreset: preset, skinBase, skinBgColor },
        });
      }
    }
  }
  assert.ok(cases.length >= 24, `只生成了 ${cases.length} 个组合，扫描不作数`);
  const bad: string[] = [];
  for (const { label, patch } of cases) {
    const vars = skinToCssVars(deriveSimple(simple(patch)), 'main', {});
    const bg = vars['--hm-base']!;
    for (const key of ['--hm-text', '--hm-text-2', '--hm-text-3'] as const) {
      const r = contrastRatio(vars[key]!, bg);
      assert.ok(r != null, `${label} 的 ${key} 解析不出颜色（${vars[key]}）`);
      if (r! < 3) bad.push(`${label} ${key}=${vars[key]} on ${bg} → ${r!.toFixed(2)}:1`);
    }
  }
  assert.deepEqual(bad, [], '这些组合的文字在真实底色上看不见：\n' + bad.join('\n'));
});

test('primary 实底 --hm-accent-fill：任何预设 / 强调色 / 基底下白字都 ≥4.5:1，hover / active 不更浅（UI-08）', () => {
  const accents = [...ACCENT_POINTS, '#3b8de0', '#4cc3ff', '#e0a13a', '#9ad0ff', '#2468c4'];
  const cases: { label: string; patch: Partial<SkinSettings> }[] = [];
  for (const preset of PRESET_IDS) {
    for (const skinBase of ['dark', 'light'] as const) {
      for (const skinAccent of accents) {
        cases.push({
          label: `${preset} / ${skinBase} / ${skinAccent}`,
          patch: { skinPreset: preset, skinBase, skinAccent },
        });
      }
    }
  }
  assert.ok(cases.length >= 100, `只生成了 ${cases.length} 个组合，扫描不作数`);
  const bad: string[] = [];
  for (const { label, patch } of cases) {
    const vars = skinToCssVars(deriveSimple(simple(patch)), 'main', {});
    const fill = contrastRatio('#ffffff', vars['--hm-accent-fill']!);
    const hover = contrastRatio('#ffffff', vars['--hm-accent-fill-hover']!);
    const active = contrastRatio('#ffffff', vars['--hm-accent-fill-active']!);
    assert.ok(fill != null && hover != null && active != null, `${label} 的 fill 三档解析不出颜色`);
    if (fill! < 4.5) bad.push(`${label} fill ${vars['--hm-accent-fill']} → ${fill!.toFixed(2)}:1`);
    if (hover! < fill! || active! < fill!) bad.push(`${label} hover / active 比 fill 还浅`);
  }
  assert.deepEqual(bad, [], '这些组合的 primary 按钮白字不达 AA：\n' + bad.join('\n'));
  // 默认强调色（#3b8de0）本身对白字只有 3.46:1——正是它需要另一档实底的原因
  assert.ok(contrastRatio('#ffffff', '#3b8de0')! < 4.5);
});

/* ───────────────────────── 舞台格（D2-05） ───────────────────────── */

/** 舞台底 `--hm-stage-bg`（半透明）叠在一种游戏像素上的实际底色（十六进制） */
function stageOver(stageBg: string, game: number): string {
  const m = /rgba?\(([^)]+)\)/.exec(stageBg);
  assert.ok(m, `--hm-stage-bg 不是 rgba 字面：${stageBg}`);
  const [r, g, b, a = 1] = m[1]!.split(',').map((x) => parseFloat(x.trim()));
  const mix = (c: number): string =>
    Math.round(c * a + game * (1 - a))
      .toString(16)
      .padStart(2, '0');
  return `#${mix(r!)}${mix(g!)}${mix(b!)}`;
}

test('舞台格文字与语义色：任何预设 / 基底 / 背景色下都按深底派生，黑 / 灰 / 白游戏画面上都读得出（D2-05）', () => {
  // 旧行为：舞台格底恒深（--hm-stage-bg），文字却直接吃悬浮层那套——「象牙」预设下
  // 留牌徽章「均可」1.09:1、「保留」/ 三选一「推荐」2.49:1、影响值 2.04–2.47:1
  const cases: { label: string; patch: Partial<SkinSettings> }[] = [];
  for (const preset of PRESET_IDS)
    for (const skinBase of ['dark', 'light'] as const)
      for (const skinBgColor of ['#151517', '#f2f2f5'])
        cases.push({
          label: `${preset} / ${skinBase} / ${skinBgColor}`,
          patch: { skinPreset: preset, skinBase, skinBgColor },
        });
  assert.ok(cases.length >= 30, `只生成了 ${cases.length} 个组合，扫描不作数`);
  // 舞台上真的会被当作文字色用的那几个（overlay.css 舞台段 + 低样本 / 影响值）
  const body = [
    '--hm-stage-text',
    '--hm-stage-text-2',
    '--hm-stage-ok-text',
    '--hm-stage-err-text',
    '--hm-stage-warn-text',
    '--hm-stage-sample-text',
    '--hm-stage-unknown',
  ];
  const bad: string[] = [];
  for (const { label, patch } of cases) {
    const vars = skinToCssVars(deriveSimple(simple(patch)), 'overlay', {});
    const stageBg = vars['--hm-stage-bg']!;
    for (const [game, min] of [
      [0, 4.5],
      [128, 4.5],
      // 舞台底 .82 不透明：正下方恰是纯白像素时最亮。舞台字是 1.05–1.55vh / 600–700，按大字 3:1
      [255, 3],
    ] as const) {
      const bg = stageOver(stageBg, game);
      for (const key of [...body, '--hm-stage-text-3']) {
        const floor = key === '--hm-stage-text-3' ? 3 : min;
        const r = contrastRatio(vars[key]!, bg);
        assert.ok(r != null, `${label} 的 ${key} 解析不出颜色（${vars[key]}）`);
        if (r! < floor)
          bad.push(`${label} ${key}=${vars[key]} on ${bg}（游戏像素 ${game}）→ ${r!.toFixed(2)}:1`);
      }
    }
  }
  assert.deepEqual(bad, [], '这些组合的舞台文字看不清：\n' + bad.join('\n'));
});

test('舞台格与基底无关：同一预设深 / 浅两档（含「基底浅 + 背景深」混搭）舞台色一致（O-06）', () => {
  let compared = 0;
  for (const preset of PRESET_IDS) {
    const stageOf = (patch: Partial<SkinSettings>): Record<string, string> => {
      const vars = skinToCssVars(
        deriveSimple(simple({ skinPreset: preset, ...patch })),
        'overlay',
        {},
      );
      const out: Record<string, string> = {};
      for (const [k, v] of Object.entries(vars)) if (k.startsWith('--hm-stage-')) out[k] = v;
      return out;
    };
    const dark = stageOf({ skinBase: 'dark' });
    assert.ok(
      Object.keys(dark).length >= 20,
      `${preset}：舞台令牌只有 ${Object.keys(dark).length} 个`,
    );
    for (const patch of [
      { skinBase: 'light' as const, skinBgColor: '#f2f2f5' },
      { skinBase: 'light' as const, skinBgColor: '#151517' },
    ]) {
      assert.deepEqual(stageOf(patch), dark, `${preset} / ${JSON.stringify(patch)}`);
      compared += 1;
    }
  }
  assert.ok(compared >= 16);
  // 色盲方案的意义是换色：舞台上也得是换过的那套，不能被锁回默认的红绿
  const cb = skinToCssVars(
    deriveSimple(simple({ skinBase: 'light', skinSemanticScheme: 'deuteranopia' })),
    'overlay',
    {},
  );
  const slate = skinToCssVars(deriveSimple(simple({ skinBase: 'light' })), 'overlay', {});
  assert.notEqual(cb['--hm-stage-ok'], slate['--hm-stage-ok']);
  assert.equal(cb['--hm-stage-ok'], SEMANTIC_SCHEMES.deuteranopia.ok);
});
