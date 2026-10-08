/**
 * r13 w3-overlay-skin-lock（LOG-r12 §6.2 ⑨ / NEW-r12-ts-overlay-skin-02）：皮肤引擎 TS ↔ Rust 的全量跨语言锁。
 *
 * 出货的 TS 悬浮层（含独立面板窗）画的是宿主 `hm_core::skin::skin_frame_vm` 的产出（`state.skin`），而悬浮层的
 * 对比度 DOM 用例（overlayPanelToneSkin / soloPanelSurfaceSkin / overlayDimRowsContrast / skinInjectDom）喂的是
 * TS 引擎（`shared/skin.ts` → 注入器）。两边写进文档的写入器与样式层叠是同一份（skinVmParityDom.test.ts 锁），
 * 所以那批对比度结论要落到出货路径上，前提就是「同一份设置，Rust 产出 ≡ TS 产出」。此前这条前提的逐键锁只有
 * `vectors.ts` 的 13 组（contractVectors.test.ts P3-3）。
 *
 * 取舍：对比度用例**保留喂 TS 引擎**，在这里加全量锁，而不是把它们改喂 Rust 向量——
 *   · TS 引擎仍在出货代码里：悬浮层回落路径（分片缺席 / 形状不对）与 TS 主窗回退（w3-switch 的一行开关）都走它，
 *     它自己的对比度必须继续直接受检；Rust 产出的对比度由「对比度用例（TS）+ 本锁（TS ≡ Rust）」传递得到；
 *   · 本锁直接核对对比度用例喂进注入器的**每一份设置**都在表里（第三个用例），平移不靠「组合差不多」的论证；
 *   · 那 4 个用例还用着 shared/skin.ts 的颜色算术，批 3 末删 TS 引擎时本来就要整体移植，现在改接线是一次性工作。
 *
 * 表由 Rust 生成：`src/shared/contract/skinMatrix.json`（`HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract`
 * 写出，门禁模式逐字节比对；规则见 `crates/hm-app/tests/ts_contract.rs` 的 `skin_matrix_*`）。内容：
 *   · r12 验收方全矩阵 harness 的 258 组（名字、规则、顺序照抄）：9 预设 × 深 / 浅 / 跟随系统 × {出厂底色, 预设底色}、
 *     × {深, 浅} × 不透明度 .3 / .4 / .7 / 1、职业 / 语义方案、自定义强调色、反档底色、photo 底图（内置纹理 /
 *     file:// / data: × cover / contain / tile）、高级层 5 种（含坏颜色 / 坏 JSON / 越界 alpha 整份回落）、
 *     custom: 与未知预设；
 *   · `contrast/*`：上面 4 个对比度用例实际喂进注入器、而 258 组没覆盖到的设置（画廊点预设再切基底、.4 / .85 / .6）。
 * 每组给 SkinFrameVM（主窗 / 悬浮层；跟随系统时另带系统浅色两套）；令牌表按「键序表 + 值表」去重，VM 里写表号。
 *
 * 比法：每组 × 系统深色（跟随系统时再加系统浅色）× 主窗 / 悬浮层 / 独立面板窗（后两者都对宿主 `overlay` 那套），
 * 令牌逐键逐值 + 键序（注入器逐键 setProperty，写入序即缓存 JSON 的字节序）+ 四个宿主属性 + `panelAlpha`
 * （主窗没有）。TS 口径与 contractVectors.test.ts 的 `tsSkinVm` 相同（那份在公共用例文件里，这里不跨文件引用）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { importRenderer, withDom } from './fixtures/dom';
import {
  PRESET_IDS,
  SKIN_SETTING_DEFAULTS,
  baseSwitchPatch,
  clampPanelAlpha,
  deriveSimple,
  presetBgColor,
  presetSkin,
  resolveColor,
  resolvedSurfaceTone,
  skinToCssVars,
  tileSurfaceTone,
  validateSkin,
  type SkinHost,
  type SkinJson,
  type SkinSettings,
} from '../shared/skin.js';
import type { SkinFrameVM, SkinHostsVM, SkinVM } from '../shared/contract/index.js';

const ROOT = path.resolve(__dirname, '../..');
const MATRIX_FILE = 'src/shared/contract/skinMatrix.json';
const BLESS_HINT =
  '改了 Rust 皮肤引擎 / 矩阵规则后执行 HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract';

type SkinInput = SkinSettings & { overlayOpacity: number };

/** 生成物里一套 VM：令牌表写成 `cssVarTables` 的表号 */
type RawVM = Omit<SkinVM, 'cssVars'> & { cssVars: number };
interface RawHosts {
  main: RawVM;
  overlay: RawVM;
}
interface RawMatrix {
  about: string;
  defaults: SkinInput;
  /** 各套令牌表的键序（去重） */
  cssVarKeys: string[][];
  /** [键序号, 按该键序排的值] */
  cssVarTables: [number, string[]][];
  cases: { name: string; patch: Partial<SkinInput>; vm: RawHosts & { autoLight?: RawHosts } }[];
}

interface MatrixCase {
  name: string;
  /** defaults + patch：与 Rust 侧喂进 skin_inputs 的同一份 */
  settings: SkinInput;
  vm: SkinFrameVM;
}

interface Matrix {
  defaults: SkinInput;
  cases: MatrixCase[];
}

/** 13 个皮肤设置键（12 个 skin* + overlayOpacity），与宿主 SKIN_FP_KEYS 同表 */
const SKIN_KEYS = [...Object.keys(SKIN_SETTING_DEFAULTS), 'overlayOpacity'] as (keyof SkinInput)[];

let cached: Matrix | undefined;

/** 读生成物并展开表号（每个用例拿到自己的一份令牌对象） */
function loadMatrix(): Matrix {
  if (cached) return cached;
  const file = path.join(ROOT, MATRIX_FILE);
  assert.ok(fs.existsSync(file), `${MATRIX_FILE} 不在：${BLESS_HINT}`);
  const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as RawMatrix;
  const tables = raw.cssVarTables.map(([order, values], i): [string, string][] => {
    const keys = raw.cssVarKeys[order];
    assert.ok(
      keys && keys.length === values.length,
      `cssVarTables[${i}]：键序 ${order} 与值的个数对不上（生成物坏了？${BLESS_HINT}）`,
    );
    return keys.map((k, j): [string, string] => [k, values[j]]);
  });
  const vm = (v: RawVM, where: string): SkinVM => {
    const entries = tables[v.cssVars];
    assert.ok(entries, `${where}：令牌表号 ${v.cssVars} 越界`);
    return { ...v, cssVars: Object.fromEntries(entries) };
  };
  const hosts = (h: RawHosts, where: string): SkinHostsVM => ({
    main: vm(h.main, `${where} / main`),
    overlay: vm(h.overlay, `${where} / overlay`),
  });
  const cases = raw.cases.map((c): MatrixCase => {
    const frame: SkinFrameVM = { ...hosts(c.vm, c.name) };
    if (c.vm.autoLight) frame.autoLight = hosts(c.vm.autoLight, `${c.name} / autoLight`);
    return { name: c.name, settings: { ...raw.defaults, ...c.patch }, vm: frame };
  });
  cached = { defaults: raw.defaults, cases };
  return cached;
}

/** 简单层 + 高级层 → 生效皮肤（注入器 resolveSkin 同口径：预设打底 → 简单层 → 高级层 ok 才采纳） */
function tsSkin(s: SkinInput, prefersLight: boolean): SkinJson {
  const simple = deriveSimple(s, prefersLight);
  const advanced = validateSkin(s.skinAdvancedJson || '{}', simple);
  return advanced.ok ? advanced.skin : simple;
}

/** TS 引擎在某宿主产出的那一套（注入器 settingsSkinVM 同口径，去掉底图协议改写） */
function tsHostVm(skin: SkinJson, s: SkinInput, host: SkinHost): SkinVM {
  const tileTone = tileSurfaceTone(skin, host);
  const vm: SkinVM = {
    cssVars: skinToCssVars(skin, host),
    base: resolvedSurfaceTone(skin),
    tileTone,
    classScheme: skin.semantic.classScheme,
    semanticScheme: skin.semantic.semanticScheme,
  };
  if (host !== 'main') vm.panelAlpha = clampPanelAlpha(s.overlayOpacity, s.skinPreset, tileTone);
  return vm;
}

const VM_FIELDS = ['base', 'tileTone', 'classScheme', 'semanticScheme', 'panelAlpha'] as const;

/** 第一处不同（令牌按位置比，键序也算）；相同回 null */
function vmDiff(got: SkinVM, want: SkinVM): string | null {
  const a = Object.entries(got.cssVars);
  const b = Object.entries(want.cssVars);
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    const x = a[i];
    const y = b[i];
    if (!x || !y || x[0] !== y[0] || x[1] !== y[1])
      return `令牌第 ${i} 项 ts=${JSON.stringify(x)} rust=${JSON.stringify(y)}（共 ${a.length} / ${b.length} 项）`;
  }
  for (const f of VM_FIELDS) {
    if (got[f] !== want[f]) return `${f} ts=${String(got[f])} rust=${String(want[f])}`;
  }
  const known = new Set<string>(['cssVars', ...VM_FIELDS]);
  const extra = [...Object.keys(got), ...Object.keys(want)].filter((k) => !known.has(k));
  return extra.length ? `多出字段 ${extra.join(', ')}` : null;
}

const HOSTS: readonly SkinHost[] = ['main', 'overlay', 'solo'];

test('皮肤全矩阵：同一份设置，宿主 SkinVM 与 TS 引擎逐键相同（主窗 / 悬浮层 / 独立面板窗 × 系统深浅色，含令牌键序）', () => {
  const { cases } = loadMatrix();
  let compared = 0;
  let expected = 0;
  const bad: string[] = [];
  for (const c of cases) {
    assert.equal(
      c.vm.autoLight !== undefined,
      c.settings.skinBase === 'auto',
      `${c.name}：autoLight 只在基底「跟随系统」时出现`,
    );
    const sets: [string, boolean, SkinHostsVM][] = [['系统深色', false, c.vm]];
    if (c.vm.autoLight) sets.push(['系统浅色', true, c.vm.autoLight]);
    expected += sets.length * HOSTS.length;
    for (const [label, prefersLight, hosts] of sets) {
      const skin = tsSkin(c.settings, prefersLight);
      for (const host of HOSTS) {
        // 独立面板窗与全屏悬浮层同表：渲染层 pickSkinVM 对 solo 也取 overlay 那套
        const want = host === 'main' ? hosts.main : hosts.overlay;
        const diff = vmDiff(tsHostVm(skin, c.settings, host), want);
        compared += 1;
        if (diff) bad.push(`${c.name} / ${label} / ${host}：${diff}`);
      }
    }
  }
  assert.equal(compared, expected);
  assert.ok(compared >= 900, `只比了 ${compared} 套，矩阵塌了？${BLESS_HINT}`);
  assert.deepEqual(
    bad.slice(0, 40),
    [],
    `${bad.length} 套 TS 与 Rust 不一致（只列前 40）——两份引擎口径分叉，出货悬浮层与对比度用例测的不是同一个东西`,
  );
});

test('皮肤全矩阵：覆盖面（验收方 258 组的各维度 + alpha 钳制各档 + 三种底图来源），出厂值与 TS 同口径', () => {
  const { defaults, cases } = loadMatrix();
  // harness 口径：TS 出厂值 + overlayOpacity .94（Rust 出厂值经 default_settings_map 抄出，两边必须同值）
  assert.deepEqual(
    defaults,
    { ...SKIN_SETTING_DEFAULTS, overlayOpacity: 0.94 },
    'Rust 出厂皮肤键与 TS 不同',
  );
  assert.deepEqual(Object.keys(defaults).sort(), [...SKIN_KEYS].sort(), '矩阵的设置键不是那 13 个');
  const names = new Set(cases.map((c) => c.name));
  assert.equal(names.size, cases.length, '用例重名：失败会定位到错的那一组');
  assert.ok(
    cases.length >= 258 + 32,
    `只有 ${cases.length} 组（验收方 258 + 对比度补 32）：${BLESS_HINT}`,
  );
  const need = (name: string): void => assert.ok(names.has(name), `矩阵缺 ${name}`);
  for (const p of PRESET_IDS) {
    for (const b of ['dark', 'light', 'auto']) {
      need(`${p}/${b}/factoryBg`);
      need(`${p}/${b}/presetBg`);
    }
    for (const b of ['dark', 'light']) {
      for (const o of ['0.3', '0.4', '0.7', '1']) need(`${p}/${b}/opacity${o}`);
      need(`${p}/${b}/customAccent`);
    }
    for (const scheme of ['frame-deuteranopia', 'frame-tritanopia', 'wow-tritanopia'])
      need(`${p}/dark/${scheme}`);
    need(`${p}/light/darkUserBg`);
    need(`${p}/dark/lightUserBg`);
    for (const tag of ['semantic', 'surface', 'badColor', 'badJson', 'hugeAlpha'])
      need(`${p}/dark/adv-${tag}`);
  }
  for (const b of ['dark', 'light'])
    for (const tag of ['builtin', 'file', 'data'])
      for (const fit of ['cover', 'contain', 'tile']) need(`photo/${b}/${tag}/${fit}`);
  for (const p of ['slate', 'ivory', 'high-contrast']) need(`${p}/auto/adv-surface`);
  need('custom:foo/dark');
  need('unknown-preset/dark');
  need('slate/dark/imageModeNoPhoto');

  // 悬浮层 alpha 钳制的每一档都被锁到：滑杆下限 .4、浅面板 .55、高对比 .7、出厂 .94、主播 / 拉满 1
  const overlays = cases.flatMap((c) => [
    c.vm.overlay,
    ...(c.vm.autoLight ? [c.vm.autoLight.overlay] : []),
  ]);
  const alphas = new Set(overlays.map((v) => v.panelAlpha));
  for (const a of [0.4, 0.55, 0.7, 0.94, 1])
    assert.ok(alphas.has(a), `没有一组的 panelAlpha = ${a}`);
  // 底图三种来源都原样进了令牌（file:// / asset: 的改写留在渲染层，不在引擎里）
  const images = overlays.map((v) => v.cssVars['--hm-panel-image'] ?? 'none');
  for (const scheme of ['asset:', 'file://', 'data:'])
    assert.ok(
      images.some((v) => v.includes(scheme)),
      `没有一组的悬浮层底图来自 ${scheme}`,
    );
  // 跟随系统：harness 21 组 + 对比度补 3 组
  assert.ok(cases.filter((c) => c.vm.autoLight).length >= 24, '跟随系统的组数塌了');
});

/** 画廊点预设写下的那组简单层键，再按设置页切「基底」的补丁切到 next（overlayPanelToneSkin `picked` / soloPanelSurfaceSkin `ivoryThen` 同式） */
function picked(
  preset: string,
  next: SkinSettings['skinBase'],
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

/** 某预设在某基底下的出厂底色（soloPanelSurfaceSkin ① / overlayDimRowsContrast combos() 同式） */
function presetBase(preset: string, base: 'dark' | 'light'): SkinSettings {
  return {
    ...SKIN_SETTING_DEFAULTS,
    skinPreset: preset,
    skinBase: base,
    skinBgColor: presetBgColor(preset, base),
  };
}

interface ContrastInput {
  from: string;
  settings: SkinInput;
  systemLight: boolean;
}

/**
 * 4 个对比度用例喂进注入器（或直接喂引擎）的每一份设置。改了那几个用例的组合，这里要一起改——
 * 否则那组新组合的结论平移不到出货的 Rust 产出（Rust 侧补 `skin_matrix_contrast_cases` 后 ts-bless）。
 */
function contrastInputs(): ContrastInput[] {
  const out: ContrastInput[] = [];
  const add = (
    from: string,
    s: SkinSettings,
    overlayOpacity: number,
    systemLight = false,
  ): void => {
    out.push({ from, settings: { ...s, overlayOpacity }, systemLight });
  };
  // overlayPanelToneSkin.test.ts：ACCEPTANCE + MIRROR_AND_BASELINE，全屏层 / 独立窗，注入 overlayOpacity .94
  for (const [preset, next, systemLight] of [
    ['slate', 'light', false],
    ['slate', 'auto', true],
    ['ivory', 'dark', false],
    ['ivory', 'auto', false],
    ['slate', 'dark', false],
    ['ivory', 'light', false],
  ] as const) {
    add(
      `overlayPanelToneSkin ${preset} → ${next}`,
      picked(preset, next, systemLight),
      0.94,
      systemLight,
    );
  }
  for (const preset of PRESET_IDS) {
    for (const base of ['dark', 'light'] as const) {
      // soloPanelSurfaceSkin ①：引擎直算独立窗令牌，不经不透明度（按出厂 .94 那组找）
      add(`soloPanelSurfaceSkin ① ${preset}/${base}`, presetBase(preset, base), 0.94);
      // overlayDimRowsContrast combos()：滑杆下限 .4 与出厂 .94 各注入一次
      add(`overlayDimRowsContrast ${preset}/${base} × .4`, presetBase(preset, base), 0.4);
      add(`overlayDimRowsContrast ${preset}/${base} × .94`, presetBase(preset, base), 0.94);
    }
  }
  // soloPanelSurfaceSkin IR-H2-02-r2：象牙 → 深色 / 跟随系统（系统深色），不回退组石板浅色，注入 .85
  add('soloPanelSurfaceSkin 象牙 → 深色', picked('ivory', 'dark', false), 0.85);
  add('soloPanelSurfaceSkin 象牙 → 跟随系统（系统深色）', picked('ivory', 'auto', false), 0.85);
  add('soloPanelSurfaceSkin 石板浅色', presetBase('slate', 'light'), 0.85);
  // skinInjectDom.test.ts：出厂 .85、换强调色 × .85 / .6、IR-E2-06 两组高级层
  add('skinInjectDom 出厂', SKIN_SETTING_DEFAULTS, 0.85);
  add('skinInjectDom 换强调色', { ...SKIN_SETTING_DEFAULTS, skinAccent: '#1e9e5a' }, 0.85);
  add(
    'skinInjectDom 换强调色 + 不透明度',
    { ...SKIN_SETTING_DEFAULTS, skinAccent: '#1e9e5a' },
    0.6,
  );
  for (const [base, baseColor] of [
    ['light', '#161820'],
    ['dark', '#f5f5f8'],
  ] as const) {
    add(
      `skinInjectDom IR-E2-06 名义 ${base} 基底 + ${baseColor}`,
      {
        ...SKIN_SETTING_DEFAULTS,
        skinAdvancedJson: JSON.stringify({ base, surface: { baseColor } }),
      },
      0.85,
    );
  }
  return out;
}

const sameInput = (a: SkinInput, b: SkinInput): boolean => SKIN_KEYS.every((k) => a[k] === b[k]);

test('皮肤全矩阵：4 个对比度用例喂进注入器的每一份设置都在锁里（对比度结论可原样平移到出货的 Rust 产出）', () => {
  const { cases } = loadMatrix();
  const inputs = contrastInputs();
  assert.ok(inputs.length >= 60, `只列了 ${inputs.length} 份对比度输入，清单塌了`);
  const missing: string[] = [];
  for (const input of inputs) {
    const hit = cases.find((c) => sameInput(c.settings, input.settings));
    if (!hit) {
      missing.push(`${input.from}：${JSON.stringify(input.settings)}`);
      continue;
    }
    // 跟随系统 + 系统浅色的组合：表里那组必须带 autoLight（第一个用例才比得到系统浅色那两套）
    if (input.systemLight && input.settings.skinBase === 'auto')
      assert.ok(hit.vm.autoLight, `${input.from}：命中的 ${hit.name} 没有系统浅色那两套`);
  }
  assert.deepEqual(
    missing,
    [],
    `这些对比度输入不在全矩阵里（TS / Rust 两边的派生不一致，或用例加了新组合）：Rust 侧补 skin_matrix_contrast_cases 后 ${BLESS_HINT}`,
  );
});

/** 不加载的 Image：注入器只拿它探测底图能否加载（矩阵里有 file:// / data: / asset: 三种底图） */
class InertImage {
  src = '';
  onerror: unknown = null;
}

test('皮肤全矩阵：宿主的每一份分片都原样通过悬浮层的形状闸（正常路径不会被误判成「不成形」而回落设置派生）', async () => {
  const { cases } = loadMatrix();
  await withDom('<div></div>', async ({ document }) => {
    document.documentElement.dataset.host = 'overlay';
    const g = globalThis as unknown as { Image: unknown };
    const origImage = g.Image;
    g.Image = InertImage;
    try {
      const skin = await importRenderer<{ applySkinVMIfChanged(frame: unknown): unknown }>(
        'skin.js',
        { fresh: true },
      );
      const rejected = cases
        .filter((c) => skin.applySkinVMIfChanged(c.vm) === false)
        .map((c) => c.name);
      assert.deepEqual(
        rejected,
        [],
        '形状闸把宿主的正常产出判成不成形：出货悬浮层会一直回落按设置派生（skin.ts isSkinFrameVM 与 SkinFrameVM 契约不符）',
      );
      // 反证：闸确实在判（不是对什么都放行）；拒收时那条一次性告警这里不打到测试输出
      const warns: string[] = [];
      const origWarn = console.warn;
      console.warn = (...args: unknown[]): void => {
        warns.push(args.map(String).join(' '));
      };
      try {
        assert.equal(skin.applySkinVMIfChanged({}), false, '形状闸没拦住 {}');
      } finally {
        console.warn = origWarn;
      }
      assert.equal(warns.length, 1, '拒收不成形分片时应告警一次');
    } finally {
      g.Image = origImage;
    }
  });
});
