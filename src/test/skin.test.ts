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
  baseSwitchPatch,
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
import type { SkinIssue, SkinSettings } from '../shared/skin.js';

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
  assert.ok(r.warnings.some((w) => w.code === 'unknownKeys'));
});

test('validateSkin：非法颜色进 errors 且不落值', () => {
  const r = validateSkin({ surface: { baseColor: 'url(http://evil/x.png)' } });
  assert.equal(r.ok, false);
  assert.ok(r.errors.some((e) => e.code === 'badColor' && e.params?.path === 'surface.baseColor'));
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
  assert.ok(r.errors.some((e) => e.code === 'schemaVersionTooNew'));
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
  assert.ok(r.errors.some((e) => e.code === 'maskOpaque'));
  assert.equal(validateSkin({ overlay: { maskBg: '#1a1c2280' } }).ok, false);
});

test('validateSkin：glassMinAlpha 不是可配置键，只给 warn', () => {
  const r = validateSkin({ overlay: { glassMinAlpha: 0 } });
  assert.equal(r.ok, true, '未知键不该让整份失败');
  assert.ok(r.warnings.some((w) => w.code === 'glassMinAlpha'));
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
  assert.ok(r.warnings.some((w) => w.code === 'v1SemanticOnly'));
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
  assert.ok(r.warnings.some((w) => w.code === 'motionReduce'));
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
  const warnings: SkinIssue[] = [];
  const vars = skinToCssVars(validateSkin({ text: { primary: '#1a1a1c' } }).skin, 'main', {
    warnings,
  });
  const text = parseColor(vars['--hm-text']!)!;
  const bg = parseColor(vars['--hm-base']!)!;
  assert.ok(contrast(text, bg) >= 3, `提亮后应 ≥3:1，实际 ${contrast(text, bg).toFixed(2)}`);
  assert.ok(warnings.some((w) => w.code === 'contrastFixed' || w.code === 'contrastFallback'));
});

test('hue 守卫定义：<30° 算近，但「≥15° 且明度差 ≥.3」豁免', () => {
  const a = parseColor('#3b8de0')!;
  assert.equal(hueTooClose(a, parseColor('#3b8de0')!), true, '同色必然近');
  assert.equal(hueTooClose(a, parseColor('#6fb07a')!), false, '蓝对绿 80° 不近');
  // 同色相但明度差足够 → 豁免不适用（色相差 0 <15°），仍算近
  assert.equal(hueTooClose(parseColor('#0a2a4a')!, parseColor('#9ccbf5')!), true);
});

test('hue 守卫：accent 落进琥珀区时改 warn，不动 accent（§2.1.3 处理分支一）', () => {
  const warnings: SkinIssue[] = [];
  const skin = deriveSimple(simple({ skinAccent: '#e0a13a' }));
  const vars = skinToCssVars(skin, 'main', { warnings });
  assert.equal(vars['--hm-accent'], '#e0a13a', 'accent 不被吸附');
  assert.equal(vars['--hm-warn'], WARN_AMBER_FALLBACK);
  assert.ok(warnings.some((w) => w.code === 'warnAmber'));
});

test('hue 守卫：accent 与 ok / err / sample 过近时吸附到预校验色点（分支二）', () => {
  const warnings: SkinIssue[] = [];
  // 紫灰 sample #9a8fb0 附近的紫
  const vars = skinToCssVars(deriveSimple(simple({ skinAccent: '#9a7fd0' })), 'main', { warnings });
  assert.notEqual(vars['--hm-accent'], '#9a7fd0');
  assert.ok(
    (ACCENT_POINTS as readonly string[]).includes(vars['--hm-accent']!),
    `应吸附到预校验色点，实际 ${vars['--hm-accent']}`,
  );
  assert.ok(warnings.some((w) => w.code === 'hueGuard'));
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

test('IR-E2-05-r1：任何预设 / 基底 / 强调色 / 色盲方案下，引导圆点白字 ≥4.5，开关 / 滑杆 / 下拉箭头 ≥3（运行期令牌，卡片层算全）', async () => {
  // 规则用哪个令牌从 CSS 现取（与 tokens.test.ts 同名用例同一批规则），令牌值换成 skinToCssVars
  // 的运行期产出，把预设 × 基底 × 强调色 × 色盲方案扫一遍；不经皮肤注入的（两档箭头、关态轨道底、
  // --hm-control-stroke 这类别名、卡片 / 输入框 / 空轨道薄层）也从 CSS 读，不在这里抄第二份
  const fs = await import('node:fs');
  const path = await import('node:path');
  const root = path.resolve(__dirname, '../..');
  const css = (rel: string): string =>
    fs
      .readFileSync(path.join(root, rel), 'utf8')
      .replace(/\r\n/g, '\n')
      .replace(/\/\*[\s\S]*?\*\//g, '');
  const comp = css('src/renderer/styles/components-main.css');
  const main = css('src/renderer/styles/main.css');
  const tokens = css('src/renderer/styles/tokens.css');
  const block = (text: string, head: string, label: string): string => {
    const at = text.indexOf(head);
    assert.ok(at >= 0, `找不到 ${label}`);
    return text.slice(at + head.length, text.indexOf('}', at));
  };
  const decl = (body: string, prop: string, label: string): string => {
    const m = new RegExp(`(?:^|[\\s;{])${prop}:\\s*([^;]+);`).exec(body);
    assert.ok(m, `${label} 缺 ${prop}`);
    return m[1]!.trim();
  };
  const tokenBlocks = {
    dark: block(tokens, ':root {', 'tokens.css A 段'),
    light: block(tokens, "html[data-base='light'] {", 'tokens.css B 段'),
  };
  /** 颜色写法 → layeredContrast 认得的 `#rrggbb` / `rgba()`：var() 先查运行期令牌，再查 tokens.css */
  const resolve = (
    raw: string,
    vars: Record<string, string>,
    tone: 'dark' | 'light',
    label: string,
    depth = 0,
  ): string => {
    assert.ok(depth < 6, `${label}：var() 链过深`);
    const ref = /^var\((--[a-z0-9-]+)\)$/.exec(raw.trim());
    if (ref) {
      const name = ref[1]!;
      if (vars[name]) return resolve(vars[name]!, vars, tone, label, depth + 1);
      const own = new RegExp(`${name}:\\s*([^;]+);`);
      const hit = own.exec(tone === 'light' ? tokenBlocks.light : '') ?? own.exec(tokenBlocks.dark);
      assert.ok(hit, `${label}：${name} 既不是皮肤注入的令牌，tokens.css 也没有声明`);
      return resolve(hit[1]!.replace(/\s+/g, ' ').trim(), vars, tone, label, depth + 1);
    }
    const c = parseColor(raw.trim());
    assert.ok(c, `${label}：解析不出颜色 ${raw}`);
    return `rgba(${c.r},${c.g},${c.b},${c.a})`;
  };
  /** 自底向上合成成一个不透明色（最底层必须不透明） */
  const flat = (layers: string[]): string => {
    const cs = layers.map((l) => parseColor(l));
    assert.ok(
      cs.every((c) => c),
      `解析不出颜色：${layers.join(' / ')}`,
    );
    const [first, ...rest] = cs as NonNullable<(typeof cs)[number]>[];
    assert.equal(first!.a, 1, `最底层必须不透明：${layers[0]}`);
    let [r, g, b] = [first!.r, first!.g, first!.b];
    for (const c of rest) {
      r = c.r * c.a + r * (1 - c.a);
      g = c.g * c.a + g * (1 - c.a);
      b = c.b * c.a + b * (1 - c.a);
    }
    return `rgba(${r},${g},${b},1)`;
  };
  const solidBorder = (body: string, label: string): string => {
    const m = /(?:^|[\s;{])border:\s*1px solid ([^;]+);/.exec(body);
    assert.ok(m, `${label} 缺 1px 实线描边`);
    return m[1]!.trim();
  };
  const strokeOf = (body: string, label: string): string => {
    const m = /stroke='%23([0-9a-f]{6}|[0-9a-f]{3})'/i.exec(body);
    assert.ok(m, `${label} 里没有箭头 stroke`);
    const hex = m[1]!.length === 3 ? [...m[1]!].map((c) => c + c).join('') : m[1]!;
    return `#${hex}`;
  };
  const arrow = {
    dark: strokeOf(block(comp, '\nselect {\n  appearance: none;', 'select 箭头'), 'select'),
    light: strokeOf(
      block(comp, "html[data-base='light'] select {", '浅色 select 箭头'),
      '浅色 select',
    ),
  };
  const rules = {
    done: block(comp, '#onboard-card .step.done .num {', '引导已完成圆点'),
    err: block(comp, '#onboard-card .step.err .num {', '引导出错圆点'),
    offTrack: block(main, '.switch-knob {', '.switch-knob'),
    offKnob: block(main, '.switch-knob::after {', '.switch-knob::after'),
    onTrack: block(main, '.switch input:checked + .switch-knob {', '开态轨道'),
    onKnob: block(main, '.switch input:checked + .switch-knob::after {', '开态 knob'),
    thumb: block(comp, "input[type='range']::-webkit-slider-thumb {", '滑杆 thumb'),
  };

  const cases: { label: string; patch: Partial<SkinSettings> }[] = [];
  for (const preset of PRESET_IDS) {
    if (preset === 'photo') continue; // 底色由底图决定（同 D2-01）
    const own = presetSkin(preset).surface.baseColor;
    const owns = typeof own === 'string' ? [own] : [own.dark, own.light];
    for (const skinBase of ['dark', 'light'] as const)
      for (const skinBgColor of new Set(['#151517', '#f2f2f5', ...owns]))
        for (const skinAccent of ['#3b8de0', ...ACCENT_POINTS])
          for (const skinSemanticScheme of [
            'default',
            'deuteranopia',
            'tritanopia',
            'high-contrast',
          ] as const)
            cases.push({
              label: `${preset} / ${skinBase} / ${skinBgColor} / ${skinAccent} / ${skinSemanticScheme}`,
              patch: { skinPreset: preset, skinBase, skinBgColor, skinAccent, skinSemanticScheme },
            });
  }
  assert.ok(cases.length >= 400, `只生成了 ${cases.length} 个组合，扫描不作数`);
  const bad: string[] = [];
  for (const { label, patch } of cases) {
    const skin = deriveSimple(simple(patch));
    const vars = skinToCssVars(skin, 'main', {});
    // data-base 按真实底色明暗定（IR-E2-06），D2-01 另锁「skin.base 与真实底色同档」
    const tone = skin.base;
    const col = (raw: string, what: string): string => resolve(raw, vars, tone, `${label} ${what}`);
    const base = col('var(--hm-base)', 'base');
    const card = [base, col('var(--hm-surface-1)', '卡片层')];
    const input = col('var(--hm-surface-3)', '输入框凹底');
    const e = parseColor(col('var(--hm-base-elevated)', '页头'))!;
    const head = `rgba(${e.r},${e.g},${e.b},.86)`;
    const need = (what: string, r: number, min: number): void => {
      if (r < min) bad.push(`${label} ${what} → ${r.toFixed(2)}:1`);
    };
    // ① 首启引导圆点：白色图标 / 数字按文字算，圆点本身对卡片按非文本算
    for (const [name, body] of [
      ['已完成', rules.done],
      ['出错', rules.err],
    ] as const) {
      const bg = col(decl(body, 'background', name), name);
      need(
        `引导${name}圆点 字 on ${bg}`,
        layeredContrast(col(decl(body, 'color', name), name), [bg]),
        4.5,
      );
      need(`引导${name}圆点 ${bg} on 卡片`, layeredContrast(bg, card), 3);
    }
    // ② 下拉箭头：输入框凹底叠在 base / 卡片 / 页头上
    const faces: [string, string[]][] = [
      ['base', [base, input]],
      ['卡片', [...card, input]],
      ['页头', [base, head, input]],
    ];
    for (const [where, layers] of faces)
      need(
        `下拉箭头 ${arrow[tone]} on 输入框（${where}）`,
        layeredContrast(arrow[tone], layers),
        3,
      );
    // ③ 开关（设置页卡片里）：半透明描边叠在轨道底上
    const offTrack = [...card, col(decl(rules.offTrack, 'background', '关态轨道'), '关态轨道')];
    const offRing = flat([...offTrack, col(solidBorder(rules.offTrack, '.switch-knob'), '描边')]);
    need('开关关态描边 on 卡片', layeredContrast(offRing, card), 3);
    const offKnob = col(decl(rules.offKnob, 'background', '关态 knob'), '关态 knob');
    need('开关关态 knob on 关态轨道', layeredContrast(offKnob, offTrack), 3);
    const onTrack = col(decl(rules.onTrack, 'background', '开态轨道'), '开态轨道');
    need(`开关开态轨道 ${onTrack} on 卡片`, layeredContrast(onTrack, card), 3);
    const onKnob = col(decl(rules.onKnob, 'background', '开态 knob'), '开态 knob');
    need(`开关开态 knob on ${onTrack}`, layeredContrast(onKnob, [...card, onTrack]), 3);
    // ④ 滑杆 thumb：描边叠在 thumb 自己的底上（background-clip 缺省 border-box）
    const thumbFill = col(decl(rules.thumb, 'background', 'thumb'), 'thumb');
    const ring = flat([thumbFill, col(solidBorder(rules.thumb, 'thumb'), 'thumb 描边')]);
    need('滑杆 thumb 描边 on 卡片', layeredContrast(ring, card), 3);
    const unfilled = [...card, col('var(--hm-track)', '空轨道')];
    need('滑杆 thumb 描边 on 未填轨道', layeredContrast(ring, unfilled), 3);
  }
  assert.deepEqual(bad, [], '这些组合的非文本对比度不达标：\n' + bad.join('\n'));
});

/* ───────────── D2-01：浅色主题进测试矩阵（侧栏 / 页头 / 卡片 / 输入框 × 两种基底） ───────────── */

/** 多层合成后的 WCAG 对比度：layers 自底向上，每层可半透明；独立实现，不复用被测模块 */
function layeredContrast(fg: string, layers: string[]): number {
  const parse = (s: string): number[] => {
    const v = s.trim();
    let m = /^#([0-9a-f]{6})$/i.exec(v);
    if (m) return [0, 2, 4].map((i) => parseInt(m![1]!.slice(i, i + 2), 16)).concat(1);
    m = /^rgba?\(([^)]+)\)$/i.exec(v);
    assert.ok(m, `解析不出颜色：${s}`);
    const p = m[1]!
      .split(/[\s,/]+/)
      .filter(Boolean)
      .map(Number);
    return [p[0]!, p[1]!, p[2]!, p[3] ?? 1];
  };
  const over = (top: number[], bottom: number[]): number[] =>
    [0, 1, 2].map((i) => top[i]! * top[3]! + bottom[i]! * (1 - top[3]!)).concat(1);
  const lin = (c: number): number => {
    const x = c / 255;
    return x <= 0.03928 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
  };
  const lum = (c: number[]): number =>
    0.2126 * lin(c[0]!) + 0.7152 * lin(c[1]!) + 0.0722 * lin(c[2]!);
  assert.ok(layers.length > 0);
  let bg = parse(layers[0]!);
  assert.equal(bg[3], 1, `最底层必须不透明：${layers[0]}`);
  for (const l of layers.slice(1)) bg = over(parse(l), bg);
  const f = over(parse(fg), bg);
  const [hi, lo] = [lum(f), lum(bg)].sort((a, b) => b - a);
  return (hi! + 0.05) / (lo! + 0.05);
}

/** `#rrggbb` / `rgba()` 的明暗档（相对亮度 <.5 记深），用来断言「data-base 与真实底色同档」 */
function toneOfColor(value: string): 'dark' | 'light' {
  const c = parseColor(value);
  assert.ok(c, `解析不出颜色：${value}`);
  const lin = (x: number): number => {
    const v = x / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  const l = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
  return l < 0.5 ? 'dark' : 'light';
}

/** 薄叠加层不经 JS 注入，取 tokens.css A / B 段的静态值（与 tokens.test 同源的四个数） */
const THIN = {
  dark: {
    card: 'rgba(255,255,255,.045)',
    active: 'rgba(255,255,255,.12)',
    input: 'rgba(0,0,0,.28)',
  },
  light: { card: 'rgba(0,0,0,.035)', active: 'rgba(0,0,0,.09)', input: 'rgba(0,0,0,.05)' },
} as const;

/**
 * 一套运行时 token（skinToCssVars 产出）在主窗四种底上的前景对：
 * 侧栏（导航文字 / 当前项）、页头（elevated 86% 叠 base）、卡片（base + surface-1）、输入框（base + surface-3）、
 * 嵌套卡片（base + 两层 surface-1，IR2-E-03）。
 * 状态徽章 / chip：`-text` 字压在「底 + 该色 14%」上（与 tokens.css 的 -soft 公式同）。
 */
function mainPairs(vars: Record<string, string>, tone: 'dark' | 'light'): [string, number][] {
  const base = vars['--hm-base']!;
  const side = vars['--hm-base-sidebar']!;
  const elev = vars['--hm-base-elevated']!;
  const elevRgb = parseColor(elev)!;
  const head = `rgba(${elevRgb.r},${elevRgb.g},${elevRgb.b},.86)`;
  const bgs: [string, string[]][] = [
    ['侧栏', [side]],
    ['侧栏当前项', [side, THIN[tone].active]],
    ['页头', [base, head]],
    ['卡片', [base, THIN[tone].card]],
    ['输入框', [base, THIN[tone].input]],
    // IR2-E-03：卡片里再叠一层卡片（指标小卡、组卡器过滤区）——深色出厂三级字 .5 在这里只有 4.39
    ['嵌套卡片', [base, THIN[tone].card, THIN[tone].card]],
  ];
  const out: [string, number][] = [];
  for (const [bgName, layers] of bgs) {
    // 当前项只有一级字（`.nav-btn[aria-current]` 取 --hm-text，图标走 accent）
    const fgs =
      bgName === '侧栏当前项' ? ['--hm-text'] : ['--hm-text', '--hm-text-2', '--hm-text-3'];
    for (const fg of fgs) out.push([`${fg} on ${bgName}`, layeredContrast(vars[fg]!, layers)]);
  }
  for (const st of ['ok', 'warn', 'err', 'sample', 'unknown', 'info']) {
    const c = parseColor(vars[`--hm-${st}`]!)!;
    const soft = `rgba(${c.r},${c.g},${c.b},.14)`;
    for (const [bgName, layers] of [bgs[3]!, bgs[2]!])
      out.push([
        `--hm-${st}-text on ${st}-soft（${bgName}）`,
        layeredContrast(vars[`--hm-${st}-text`]!, [...layers, soft]),
      ]);
  }
  return out;
}

test('D2-01：基底切浅色 / 跟随系统 + 系统浅色而背景色仍是出厂深色时，主题整套变浅，侧栏 / 页头 / 卡片 / 输入框文字都 ≥4.5:1', () => {
  // 09-15 真机反馈「浅色模式下菜单项都不见了」的原路径：普通模式只露「基底」一个外观控件，
  // skinBgColor 的出厂值是深色 #151517 —— 修复前侧栏导航 1.05:1、当前项 1.32:1。
  // dbff849 的断言只拿 --hm-base 比，侧栏 / 页头不在覆盖面里（假绿）。
  const cases: { label: string; patch: Partial<SkinSettings>; light: boolean }[] = [];
  for (const preset of PRESET_IDS) {
    if (preset === 'photo') continue; // 底色由底图决定
    const own = presetSkin(preset).surface.baseColor;
    const owns = typeof own === 'string' ? [own] : [own.dark, own.light];
    for (const [skinBase, light] of [
      ['dark', false],
      ['light', false],
      ['auto', true],
      ['auto', false],
    ] as const) {
      for (const skinBgColor of new Set(['#151517', '#f2f2f5', ...owns])) {
        cases.push({
          label: `${preset} / ${skinBase}${skinBase === 'auto' ? (light ? '(系统浅)' : '(系统深)') : ''} / ${skinBgColor}`,
          patch: { skinPreset: preset, skinBase, skinBgColor },
          light,
        });
      }
    }
  }
  assert.ok(cases.length >= 64, `只生成了 ${cases.length} 个组合，扫描不作数`);
  const bad: string[] = [];
  for (const { label, patch, light } of cases) {
    const skin = deriveSimple(simple(patch), light);
    const vars = skinToCssVars(skin, 'main', {});
    const want = resolveSkinBase(patch.skinBase!, light);
    // 用户没动过的出厂底色（本侧 / 对侧 / 别的预设的默认）不该把基底选择架空
    if (skin.base !== want) bad.push(`${label}：基底应为 ${want}，实际 ${skin.base}`);
    const tone = toneOfColor(vars['--hm-base']!);
    if (tone !== skin.base) bad.push(`${label}：data-base=${skin.base} 但真实底色是${tone}`);
    for (const [pair, r] of mainPairs(vars, skin.base))
      if (r < 4.5) bad.push(`${label} ${pair} → ${r.toFixed(2)}:1`);
  }
  assert.deepEqual(bad, [], '这些组合在主窗上看不清：\n' + bad.join('\n'));
});

test('D2-01：自定义背景色与基底明暗相反时，底色说了算 —— 调色板整套跟着换，侧栏不会浅底浅字', () => {
  const bad: string[] = [];
  for (const [skinBase, skinBgColor, want] of [
    ['light', '#2a2a40', 'dark'],
    ['dark', '#e8e0d0', 'light'],
    ['auto', '#1e2a1e', 'dark'],
  ] as const) {
    for (const preset of ['slate', 'ink', 'ivory', 'high-contrast'] as const) {
      const skin = deriveSimple(simple({ skinPreset: preset, skinBase, skinBgColor }), true);
      const vars = skinToCssVars(skin, 'main', {});
      const label = `${preset} / ${skinBase} / ${skinBgColor}`;
      if (vars['--hm-base'] !== skinBgColor)
        bad.push(`${label}：自定义底色没生效（${vars['--hm-base']}）`);
      if (skin.base !== want) bad.push(`${label}：基底应跟底色走 ${want}，实际 ${skin.base}`);
      for (const [pair, r] of mainPairs(vars, skin.base))
        if (r < 4.5) bad.push(`${label} ${pair} → ${r.toFixed(2)}:1`);
    }
  }
  assert.deepEqual(bad, [], bad.join('\n'));
});

test('IR2-E-06：主窗强调色当图标 / 细线用时，侧栏 / 侧栏当前项 / 卡片 / 嵌套卡片都 ≥3:1，段位标注字（--hm-accent-text）在卡片上 ≥4.5', () => {
  // 普通模式「外观 · 浅色」= 石板预设 + 浅色基底、「跟随系统 + 系统浅色」：强调色沿用出厂 #3b8de0，
  // 只对基底校过 3:1（3.10），侧栏当前项图标 2.34、logo 2.86、卡片上的 info 图标 / 段位折线 2.87
  const cases: { label: string; patch: Partial<SkinSettings>; light: boolean }[] = [];
  for (const preset of PRESET_IDS) {
    if (preset === 'photo') continue; // 底色由底图决定（同 D2-01）
    for (const [skinBase, light] of [
      ['dark', false],
      ['light', false],
      ['auto', true],
      ['auto', false],
    ] as const)
      for (const skinAccent of new Set(['#3b8de0', '#2468c4', ...ACCENT_POINTS]))
        cases.push({
          label: `${preset} / ${skinBase}${skinBase === 'auto' ? (light ? '(系统浅)' : '(系统深)') : ''} / ${skinAccent}`,
          patch: { skinPreset: preset, skinBase, skinAccent },
          light,
        });
  }
  assert.ok(cases.length >= 200, `只生成了 ${cases.length} 个组合，扫描不作数`);
  const bad: string[] = [];
  for (const { label, patch, light } of cases) {
    const skin = deriveSimple(simple(patch), light);
    const vars = skinToCssVars(skin, 'main', {});
    const tone = skin.base;
    const base = vars['--hm-base']!;
    const side = vars['--hm-base-sidebar']!;
    const faces: [string, string[]][] = [
      ['base', [base]],
      ['侧栏', [side]],
      ['侧栏当前项', [side, THIN[tone].active]],
      ['卡片', [base, THIN[tone].card]],
      ['嵌套卡片', [base, THIN[tone].card, THIN[tone].card]],
    ];
    for (const [where, layers] of faces) {
      const r = layeredContrast(vars['--hm-accent']!, layers);
      if (r < 3)
        bad.push(`${label} --hm-accent ${vars['--hm-accent']} on ${where} → ${r.toFixed(2)}`);
    }
    for (const [where, layers] of faces.slice(3)) {
      const r = layeredContrast(vars['--hm-accent-text']!, layers);
      if (r < 4.5)
        bad.push(
          `${label} --hm-accent-text ${vars['--hm-accent-text']} on ${where} → ${r.toFixed(2)}`,
        );
    }
  }
  assert.deepEqual(bad, [], '这些组合的强调色图标 / 标注看不清：\n' + bad.join('\n'));

  // 深色出厂值不受护栏影响（六个预校验色点在深色各层本就 ≥3.6）
  assert.equal(skinToCssVars(deriveSimple(simple()), 'main', {})['--hm-accent'], '#3b8de0');
  // 反证：修前石板 + 浅色基底原样沿用 #3b8de0，压在侧栏当前项上确实 <3
  const slateLight = skinToCssVars(deriveSimple(simple({ skinBase: 'light' })), 'main', {});
  assert.ok(
    layeredContrast('#3b8de0', [slateLight['--hm-base-sidebar']!, THIN.light.active]) < 3,
    '#3b8de0 在浅色侧栏当前项上本应 <3（IR2-E-06 实测 2.34）',
  );
  assert.notEqual(slateLight['--hm-accent'], '#3b8de0', '石板 + 浅色基底的强调色应已压暗');
});

test('IR2-E-06：段位 / MMR 折线的末点标注是 11px 文字，走 --hm-accent-text 而不是继承 --hm-accent', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const css = fs.readFileSync(
    path.join(path.resolve(__dirname, '../..'), 'src/renderer/styles/main.css'),
    'utf8',
  );
  const at = css.indexOf('.rank-spark-label {');
  assert.ok(at > 0, 'main.css 缺 .rank-spark-label');
  const body = css.slice(at, css.indexOf('}', at));
  assert.match(body, /color:\s*var\(--hm-accent-text\)/);
});

test('D2-01：高级层 JSON 写出「浅基底 + 深底色」时，侧栏 / 页头 / 线跟真实底色走', () => {
  const res = validateSkin(
    JSON.stringify({ base: 'light', surface: { baseColor: '#161820' } }),
    deriveSimple(simple()),
  );
  assert.ok(res.ok, JSON.stringify(res.errors));
  const vars = skinToCssVars(res.skin, 'main', {});
  assert.equal(vars['--hm-base'], '#161820');
  assert.equal(toneOfColor(vars['--hm-base-sidebar']!), 'dark');
  assert.equal(toneOfColor(vars['--hm-base-elevated']!), 'dark');
  // 线画在底上：深底配浅线
  assert.equal(toneOfColor(vars['--hm-line']!), 'light');
  const bad = mainPairs(vars, 'dark')
    .filter(([, r]) => r < 4.5)
    .map(([pair, r]) => `${pair} → ${r.toFixed(2)}`);
  assert.deepEqual(bad, [], bad.join('\n'));
});

test('D2-01：设置页切基底时，与新基底明暗相反的背景色一并换成该预设在新基底下的底色', () => {
  // 出厂深色底 + 点「浅色」→ 连同背景色一起写（像 presetPatch 一样），取色器回显与实际一致
  assert.deepEqual(baseSwitchPatch(simple(), 'light'), {
    skinBase: 'light',
    skinBgColor: '#f2f2f5',
  });
  // 同向不动背景色
  assert.deepEqual(baseSwitchPatch(simple({ skinBase: 'light', skinBgColor: '#f2f2f5' }), 'dark'), {
    skinBase: 'dark',
    skinBgColor: '#151517',
  });
  assert.deepEqual(baseSwitchPatch(simple({ skinBgColor: '#202030' }), 'dark'), {
    skinBase: 'dark',
  });
  // 预设只写了深色底（炭墨）：浅色一侧回落到默认调色板的浅底
  assert.deepEqual(
    baseSwitchPatch(simple({ skinPreset: 'ink', skinBgColor: '#0f0f10' }), 'light'),
    {
      skinBase: 'light',
      skinBgColor: '#f2f2f5',
    },
  );
  // 跟随系统：按点下时的系统偏好落档
  assert.deepEqual(baseSwitchPatch(simple(), 'auto', true), {
    skinBase: 'auto',
    skinBgColor: '#f2f2f5',
  });
  assert.deepEqual(baseSwitchPatch(simple(), 'auto', false), { skinBase: 'auto' });
  // 自定义深色底 + 点浅色：同样换掉（否则底色说了算，点了等于没点）
  assert.deepEqual(baseSwitchPatch(simple({ skinBgColor: '#202030' }), 'light'), {
    skinBase: 'light',
    skinBgColor: '#f2f2f5',
  });
});

/* ───────────── D1-09：shared 层只产出码与参数，人话交给 locale ───────────── */

test('D1-09：校验 / 守卫 / 兜底只产出 {code, params}（无中文），每个码两份 locale 都有 skin.issue.<code> 且占位符对得上', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const root = path.resolve(__dirname, '../..');
  const zh = JSON.parse(fs.readFileSync(path.join(root, 'locales/zh-CN.json'), 'utf8')) as Record<
    string,
    string
  >;
  const en = JSON.parse(fs.readFileSync(path.join(root, 'locales/en-US.json'), 'utf8')) as Record<
    string,
    string
  >;
  type Issue = { code: string; params?: Record<string, string | number> };
  const issues: Issue[] = [];
  const collect = (r: { warnings: unknown[]; errors: unknown[] }): void => {
    issues.push(...(r.warnings as Issue[]), ...(r.errors as Issue[]));
  };
  collect(validateSkin('{bad'));
  collect(validateSkin('x'.repeat(MAX_SKIN_JSON_BYTES + 1)));
  collect(validateSkin('[]'));
  collect(validateSkin(JSON.stringify({ schemaVersion: 0 })));
  collect(validateSkin(JSON.stringify({ schemaVersion: SKIN_SCHEMA_VERSION + 1 })));
  collect(
    validateSkin(
      JSON.stringify({
        surface: { baseColor: 'url(x)', surfaceRgb: 'nope', image: { src: 'http://evil' } },
        overlay: { rowRgb: '1 2', stageBg: 'x', maskBg: 'rgba(0,0,0,.5)', glassMinAlpha: 0.2 },
        motion: { reduce: false },
        semantic: { classScheme: 'x', semanticScheme: 'x', classColors: {} },
        extra: 1,
      }),
      { ...DEFAULT_SKIN, motion: { ...DEFAULT_SKIN.motion, reduce: true } },
    ),
  );
  const guard: unknown[] = [];
  skinToCssVars(deriveSimple(simple({ skinAccent: '#e0a13a' })), 'main', {
    warnings: guard as never,
  });
  skinToCssVars(deriveSimple(simple({ skinAccent: '#9a7fd0' })), 'main', {
    warnings: guard as never,
  });
  const low = deriveSimple(simple());
  low.text.primary = '#1a1a1a';
  low.status.ok = '#161616';
  skinToCssVars(low, 'main', { warnings: guard as never });
  issues.push(...(guard as Issue[]));

  assert.ok(issues.length >= 15, `只收集到 ${issues.length} 条，覆盖面不作数`);
  const bad: string[] = [];
  const codes = new Set<string>();
  for (const issue of issues) {
    if (!issue || typeof issue !== 'object' || typeof issue.code !== 'string') {
      bad.push(`不是 {code, params}：${JSON.stringify(issue)}`);
      continue;
    }
    codes.add(issue.code);
    if (/[一-鿿]/.test(JSON.stringify(issue))) bad.push(`带中文：${JSON.stringify(issue)}`);
    for (const [lang, table] of [
      ['zh-CN', zh],
      ['en-US', en],
    ] as const) {
      const tpl = table[`skin.issue.${issue.code}`];
      if (!tpl) {
        bad.push(`${lang} 缺 skin.issue.${issue.code}`);
        continue;
      }
      for (const m of tpl.matchAll(/\{(\w+)\}/g))
        if (!(m[1]! in (issue.params ?? {})))
          bad.push(
            `${lang} skin.issue.${issue.code} 要 {${m[1]}}，${JSON.stringify(issue.params)} 没给`,
          );
    }
  }
  assert.ok(codes.size >= 12, `只覆盖到 ${codes.size} 种码：${[...codes].join(', ')}`);
  assert.deepEqual(bad, [], bad.join('\n'));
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
