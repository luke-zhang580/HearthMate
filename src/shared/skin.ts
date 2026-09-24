/**
 * 皮肤系统（FINAL-SPEC v1.1 §7）—— 纯逻辑，主窗 / 悬浮层 / 测试三方共用。
 *
 * 放在 `src/shared/` 而不是规范原文写的 `src/renderer/src/shared/`：渲染层的 tsconfig 是
 * `noEmit`，产物不进 `.test-dist`，规范 §7.5 要求的 `skin.test.ts` 就跑不起来。`src/shared`
 * 是仓库里既有的「渲染层 + 主进程 + 测试」三方共享层（见 `shared/overlay.ts`），语义一致。
 *
 * 职责边界：
 *   · 本模块只产出 `--hm-*` 的**字符串值**，不碰 DOM、不碰宿主 API；
 *   · 仍在用的旧名（`--surface / --accent / --radius-sm …`）由 tokens.css C 段 `var()` 自动跟随，
 *     注入器**不写旧名**（§7.5）；
 *   · 语义层（稀有度 / 品质 / 费用 / 符文 / 职业色）默认不随皮肤变，v1 只接受
 *     `classScheme` 与 `semanticScheme` 两个枚举，不接受任何 hex（§3.9 / §7.2）。
 */

/* ═══════════════════════ 类型 ═══════════════════════ */

export const SKIN_SCHEMA_VERSION = 1;

type SkinBase = 'dark' | 'light';
/**
 * 设置页「基底」档位。`auto` 不是一种底色，而是「跟系统深浅色走」——
 * 系统偏好只有宿主环境知道（主进程与纯函数测试都取不到），所以它在 deriveSimple
 * 入口就被解析成 dark / light，SkinJson.base 永远是确定的两档之一。
 */
type SkinBaseSetting = SkinBase | 'auto';

/** `auto` → 按系统偏好落档；其余原样返回（幂等，可重复调用） */
export function resolveSkinBase(value: SkinBaseSetting, prefersLight: boolean): SkinBase {
  return value === 'auto' ? (prefersLight ? 'light' : 'dark') : value;
}
type SkinFit = 'cover' | 'contain' | 'tile';
type ClassScheme = 'wow' | 'frame';
type SemanticScheme = 'default' | 'deuteranopia' | 'tritanopia' | 'high-contrast';

/** 颜色值：字符串，或 `{ dark, light }` 成对对象（按 `base` 取值） */
type SkinColor = string | { dark?: string; light?: string };

interface SkinImage {
  src: string;
  mask: number;
  blur: number;
  fit: SkinFit;
  position: string;
}

export interface SkinJson {
  schemaVersion: number;
  name: string;
  description: string;
  base: SkinBase;
  surface: {
    baseColor: SkinColor;
    sidebarColor: SkinColor;
    elevatedColor: SkinColor;
    surfaceRgb: string;
    line: SkinColor;
    lineStrong: SkinColor;
    image: SkinImage;
  };
  text: {
    primary: SkinColor;
    secondary: SkinColor;
    tertiary: SkinColor;
    onTile: SkinColor;
    /** 'auto' = 跟随 base（深色双层阴影 / 浅色 none）；'none' = 关掉 */
    tileShadow: 'auto' | 'none';
  };
  accent: {
    color: SkinColor;
    hover: SkinColor | '';
    softPct: number;
    linePct: number;
    text: SkinColor | '';
  };
  status: {
    ok: SkinColor;
    warn: SkinColor;
    err: SkinColor;
    info: SkinColor | '';
    sample: SkinColor;
    unknown: SkinColor;
  };
  overlay: {
    surfaceRgb: string;
    rowRgb: string;
    shadeRgb: string;
    blur: number;
    saturate: number;
    chipAlpha: number;
    popAlpha: number;
    image: SkinImage;
    stageBg: string;
    maskBg: string;
  };
  shape: {
    radiusXs: number;
    radiusSm: number;
    radiusMd: number;
    radiusLg: number;
    radiusPanel: number;
  };
  motion: { fast: number; base: number; reduce: boolean };
  semantic: { classScheme: ClassScheme; semanticScheme: SemanticScheme };
}

/**
 * 校验 / 守卫 / 兜底产生的一条提示（D1-09）：shared 层只产出**码与参数**，人话由渲染层按
 * `skin.issue.<code>` 取当前语言的模板格式化——此前这里直接写中文句子，英文界面原样上屏。
 * `params.n` 为数时渲染层走复数（`<key>.one`）。
 */
export interface SkinIssue {
  code: SkinIssueCode;
  params?: Record<string, string | number>;
}

/** 全部提示码（locale 覆盖面由 skin.test 对拍） */
export const SKIN_ISSUE_CODES = [
  'imageSrc',
  'tooLarge',
  'jsonParse',
  'notObject',
  'schemaVersionInvalid',
  'schemaVersionTooNew',
  'badColor',
  'badRgbTriple',
  'maskOpaque',
  'glassMinAlpha',
  'motionReduce',
  'classScheme',
  'semanticScheme',
  'v1SemanticOnly',
  'unknownKeys',
  'contrastFallback',
  'warnAmber',
  'hueGuard',
  'contrastFixed',
] as const;
export type SkinIssueCode = (typeof SKIN_ISSUE_CODES)[number];

const issue = (code: SkinIssueCode, params?: SkinIssue['params']): SkinIssue =>
  params ? { code, params } : { code };

interface SkinValidation {
  ok: boolean;
  skin: SkinJson;
  /** 直接可注入的 `--hm-*` 表（host = 'main'） */
  tokens: Record<string, string>;
  warnings: SkinIssue[];
  errors: SkinIssue[];
  /** 被忽略的未知键数量（§7.2：未知键忽略并列出计数） */
  unknownKeys: number;
}

/** `skinToCssVars` 的宿主：主窗 / 全屏悬浮层 / 独立面板窗 */
export type SkinHost = 'main' | 'overlay' | 'solo';

/** `userData/skins/index.json` 中对渲染层公开的命名预设摘要。 */
export interface UserSkinPreset {
  id: string;
  name: string;
  createdAt: number;
  updatedAt: number;
}

export interface UserSkinPresetSelection {
  preset: UserSkinPreset;
  json: string;
  /** 槽内底图的渲染层 URL；无底图时为空串。 */
  image: string;
}

/* ═══════════════════════ 颜色工具 ═══════════════════════ */

interface Rgb {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** §7.2 颜色白名单：出现这些片段一律拒绝（防 JSON 注入 CSS） */
const COLOR_BLOCKLIST = /url\(|var\(|expression|calc\(|;|@|\/\*/i;
const HEX_RE = /^#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const RGB_RE = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:[\s,/]+([\d.]+%?))?\s*\)$/i;

/** 解析颜色；非法（含黑名单片段）返回 undefined */
export function parseColor(value: unknown): Rgb | undefined {
  if (typeof value !== 'string') return undefined;
  const s = value.trim();
  if (!s || s.length > 64 || COLOR_BLOCKLIST.test(s)) return undefined;
  if (HEX_RE.test(s)) {
    const hex = s.slice(1);
    const wide = hex.length <= 4;
    const part = (i: number): number => {
      const chunk = wide ? hex[i]! + hex[i]! : hex.slice(i * 2, i * 2 + 2);
      return parseInt(chunk, 16);
    };
    const hasAlpha = hex.length === 4 || hex.length === 8;
    return { r: part(0), g: part(1), b: part(2), a: hasAlpha ? part(3) / 255 : 1 };
  }
  const m = RGB_RE.exec(s);
  if (!m) return undefined;
  const num = (t: string | undefined, fallback: number): number => {
    if (t === undefined) return fallback;
    const n = t.endsWith('%') ? Number(t.slice(0, -1)) / 100 : Number(t);
    return Number.isFinite(n) ? n : fallback;
  };
  const r = num(m[1], NaN);
  const g = num(m[2], NaN);
  const b = num(m[3], NaN);
  if (![r, g, b].every((n) => Number.isFinite(n) && n >= 0 && n <= 255)) return undefined;
  const a = Math.min(1, Math.max(0, num(m[4], 1)));
  return { r: Math.round(r), g: Math.round(g), b: Math.round(b), a };
}

/** 合法性检查（不关心值，只关心「能不能写进 CSS」） */
export function isColor(value: unknown): boolean {
  return parseColor(value) !== undefined;
}

function rgbToHex({ r, g, b }: Rgb): string {
  const h = (n: number): string =>
    Math.max(0, Math.min(255, Math.round(n)))
      .toString(16)
      .padStart(2, '0');
  return `#${h(r)}${h(g)}${h(b)}`;
}

/** `"r g b"` 三整数（§7.2：surfaceRgb / rowRgb / shadeRgb 只接受这种形式） */
export function parseRgbTriple(value: unknown): string | undefined {
  if (typeof value !== 'string') return undefined;
  const parts = value.trim().split(/\s+/);
  if (parts.length !== 3) return undefined;
  const nums = parts.map(Number);
  return nums.every((n) => Number.isInteger(n) && n >= 0 && n <= 255) ? nums.join(' ') : undefined;
}

const srgb = (c: number): number => {
  const v = c / 255;
  return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};

function luminance(c: Rgb): number {
  return 0.2126 * srgb(c.r) + 0.7152 * srgb(c.g) + 0.0722 * srgb(c.b);
}

/** WCAG 对比度；alpha <1 时先按 `over` 底色合成 */
export function contrast(fg: Rgb, bg: Rgb): number {
  const f = fg.a >= 1 ? fg : over(fg, bg);
  const a = luminance(f);
  const b = luminance(bg);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

/** alpha 合成到不透明底 */
export function over(fg: Rgb, bg: Rgb): Rgb {
  const a = fg.a;
  return {
    r: fg.r * a + bg.r * (1 - a),
    g: fg.g * a + bg.g * (1 - a),
    b: fg.b * a + bg.b * (1 - a),
    a: 1,
  };
}

interface Hsl {
  h: number;
  s: number;
  l: number;
}

function toHsl({ r, g, b }: Rgb): Hsl {
  const rr = r / 255;
  const gg = g / 255;
  const bb = b / 255;
  const max = Math.max(rr, gg, bb);
  const min = Math.min(rr, gg, bb);
  const l = (max + min) / 2;
  const d = max - min;
  if (d === 0) return { h: 0, s: 0, l };
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h: number;
  if (max === rr) h = ((gg - bb) / d + (gg < bb ? 6 : 0)) * 60;
  else if (max === gg) h = ((bb - rr) / d + 2) * 60;
  else h = ((rr - gg) / d + 4) * 60;
  return { h, s, l };
}

function fromHsl({ h, s, l }: Hsl): Rgb {
  const hue = ((h % 360) + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = l - c / 2;
  const seg = Math.floor(hue / 60) % 6;
  const table: [number, number, number][] = [
    [c, x, 0],
    [x, c, 0],
    [0, c, x],
    [0, x, c],
    [x, 0, c],
    [c, 0, x],
  ];
  const [r, g, b] = table[seg]!;
  return { r: (r + m) * 255, g: (g + m) * 255, b: (b + m) * 255, a: 1 };
}

/** 最小角距（0–180） */
function hueDistance(a: number, b: number): number {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
}

/**
 * §2.1.3 hue 守卫定义：两色「过近」= 色相差 <30°，
 * 且不满足「色相差 ≥15° 且 HLS 明度差 ≥.3」的明度豁免。
 */
export function hueTooClose(a: Rgb, b: Rgb): boolean {
  const ha = toHsl(a);
  const hb = toHsl(b);
  const dh = hueDistance(ha.h, hb.h);
  if (dh >= 30) return false;
  const exempt = dh >= 15 && Math.abs(ha.l - hb.l) >= 0.3;
  return !exempt;
}

/** 同色相 L±20 的兜底（§7.2 对比度兜底）：朝远离底色的方向调明度 */
function adjustLightness(c: Rgb, towardsLight: boolean, step = 0.2): Rgb {
  const hsl = toHsl(c);
  return fromHsl({
    ...hsl,
    l: Math.min(0.97, Math.max(0.03, hsl.l + (towardsLight ? step : -step))),
  });
}

/* ═══════════════════════ 语义层表 ═══════════════════════ */

/** §3.1 职业色两表 */
export const CLASS_COLORS: Record<ClassScheme, Record<string, string>> = {
  wow: {
    MAGE: '#69ccf0',
    HUNTER: '#abd473',
    PALADIN: '#f58cba',
    WARRIOR: '#c79c6e',
    DRUID: '#ff7d0a',
    PRIEST: '#d8d8d8',
    ROGUE: '#fff569',
    SHAMAN: '#3f8fe6',
    WARLOCK: '#9482c9',
    DEMONHUNTER: '#a330c9',
    DEATHKNIGHT: '#c41f3b',
    NEUTRAL: '#7f8fa6',
  },
  frame: {
    MAGE: '#4f8fd6',
    HUNTER: '#3f8f45',
    PALADIN: '#e2b53a',
    WARRIOR: '#c23b34',
    DRUID: '#9c6b3d',
    PRIEST: '#cfd6dc',
    ROGUE: '#7b7f8a',
    SHAMAN: '#4d5fc2',
    WARLOCK: '#8a5aa8',
    DEMONHUNTER: '#4d9a3a',
    DEATHKNIGHT: '#5a8fb3',
    NEUTRAL: '#8e8e93',
  },
};

/** §3.1 浅色基底下 wow 表的自动深化（只列有值的） */
const CLASS_COLORS_LIGHT: Record<string, string> = {
  MAGE: '#2f8fc4',
  HUNTER: '#5e9a2f',
  PALADIN: '#d66b9d',
  PRIEST: '#8f99a6',
  ROGUE: '#b8a52e',
};

/** §3.8 三套色盲方案；`warn` 有值表示该方案下 warn 必须换色 */
export const SEMANTIC_SCHEMES: Record<
  SemanticScheme,
  { ok: string; err: string; sample: string; warn?: string }
> = {
  default: { ok: '#6fb07a', err: '#d05a4e', sample: '#9a8fb0' },
  deuteranopia: { ok: '#3a8dde', err: '#e07b1d', sample: '#a394c9', warn: '#f0d24a' },
  tritanopia: { ok: '#2fa88f', err: '#e0457a', sample: '#a394c9' },
  'high-contrast': { ok: '#5cf08a', err: '#ff6b6b', sample: '#ffd166', warn: '#ffa62b' },
};

/** §7.1-4 六个预校验强调色点（accent 被 hue 守卫吸附时只能落在这些点上） */
export const ACCENT_POINTS = [
  '#3b8de0',
  '#30b0c7',
  '#2fa3a0',
  '#e0a13a',
  '#d94f9a',
  '#6a7fe0',
] as const;

/** §2.1.3：accent 落进金 / 琥珀区时，warn 自动改橙 */
export const WARN_AMBER_FALLBACK = '#e08a3c';
const WARN_AMBER_FALLBACK_TEXT = '#f0a866';

/* ═══════════════════════ 默认皮肤 ═══════════════════════ */

const NO_IMAGE: SkinImage = { src: '', mask: 0.55, blur: 6, fit: 'cover', position: 'center' };

export const DEFAULT_SKIN: SkinJson = {
  schemaVersion: SKIN_SCHEMA_VERSION,
  name: 'slate',
  description: '',
  base: 'dark',
  surface: {
    baseColor: { dark: '#151517', light: '#f2f2f5' },
    sidebarColor: { dark: '#111113', light: '#e9e9ee' },
    elevatedColor: { dark: '#1c1c1f', light: '#ffffff' },
    surfaceRgb: '21 21 23',
    line: { dark: 'rgba(255,255,255,.08)', light: 'rgba(0,0,0,.09)' },
    lineStrong: { dark: 'rgba(255,255,255,.14)', light: 'rgba(0,0,0,.16)' },
    image: { ...NO_IMAGE },
  },
  text: {
    primary: { dark: '#f2f2f4', light: '#1c1c1e' },
    // 浅色二 / 三级：.62 的三级字叠到卡片 / 侧栏 / 输入框上只有 4.41–4.47:1（D1-08），提到 .66；
    // 二级同步提到 .74，保持「二级比三级深」的层级。深色三级 .5 → .55：卡片里再叠一层卡片
    //（指标小卡、组卡器过滤区）只有 4.39:1（IR2-E-03），与 tokens.css A 段同值
    secondary: { dark: 'rgba(242,242,244,.64)', light: 'rgba(28,28,30,.74)' },
    tertiary: { dark: 'rgba(242,242,244,.55)', light: 'rgba(28,28,30,.66)' },
    onTile: '#ffffff',
    tileShadow: 'auto',
  },
  accent: {
    color: { dark: '#3b8de0', light: '#2468c4' },
    hover: { dark: '#5aa0e8', light: '#1f5cb0' },
    softPct: 14,
    linePct: 45,
    text: { dark: '#8fbfef', light: '#1f5cb0' },
  },
  status: {
    ok: { dark: '#6fb07a', light: '#2e7a40' },
    warn: { dark: '#d9a441', light: '#93601a' },
    err: { dark: '#d05a4e', light: '#b5453a' },
    info: '',
    sample: { dark: '#9a8fb0', light: '#6f6390' },
    unknown: { dark: '#8a93a8', light: '#646b78' },
  },
  overlay: {
    surfaceRgb: '15 16 22',
    rowRgb: '35 36 43',
    shadeRgb: '15 16 22',
    blur: 14,
    saturate: 1.25,
    chipAlpha: 0.8,
    popAlpha: 0.96,
    image: { ...NO_IMAGE },
    stageBg: 'rgba(12,12,16,.82)',
    maskBg: '#1a1c22',
  },
  shape: { radiusXs: 4, radiusSm: 6, radiusMd: 8, radiusLg: 12, radiusPanel: 14 },
  motion: { fast: 120, base: 160, reduce: false },
  semantic: { classScheme: 'wow', semanticScheme: 'default' },
};

/** 深拷贝（结构固定，JSON 往返足够且不会碰到函数 / Date） */
function clone<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

/** §7.3 内置预设：只写与默认不同的部分，`presetSkin()` 负责与 DEFAULT_SKIN 合并 */
export type PresetId =
  | 'slate'
  | 'ink'
  | 'charcoal-gold'
  | 'deep-sea'
  | 'ivory'
  | 'high-contrast'
  | 'colorblind'
  | 'streamer'
  | 'photo';

export const PRESET_IDS: readonly PresetId[] = [
  'slate',
  'ink',
  'charcoal-gold',
  'deep-sea',
  'ivory',
  'high-contrast',
  'colorblind',
  'streamer',
  'photo',
];

type DeepPartial<T> = { [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K] };

export const SKIN_PRESETS: Record<PresetId, DeepPartial<SkinJson>> = {
  slate: { name: 'slate' },
  ink: {
    name: 'ink',
    surface: { baseColor: '#0f0f10', sidebarColor: '#0a0a0b', surfaceRgb: '15 15 16' },
    text: { primary: '#f7f7f5' },
    accent: { color: '#e0a13a' },
    overlay: { surfaceRgb: '8 8 10' },
  },
  'charcoal-gold': {
    name: 'charcoal-gold',
    surface: {
      baseColor: '#1a1614',
      sidebarColor: '#141110',
      elevatedColor: '#221d1a',
      surfaceRgb: '26 22 20',
      line: 'rgba(255,238,220,.09)',
    },
    text: { primary: '#f4ede4' },
    accent: { color: '#e0a13a' },
    overlay: { surfaceRgb: '24 20 18', rowRgb: '42 36 31', shadeRgb: '24 20 18' },
    semantic: { classScheme: 'frame' },
  },
  'deep-sea': {
    name: 'deep-sea',
    surface: { baseColor: '#121722', sidebarColor: '#0e121a', surfaceRgb: '18 23 34' },
    accent: { color: '#3f9be8' },
    overlay: { surfaceRgb: '14 20 32', rowRgb: '30 40 58', shadeRgb: '14 20 32' },
  },
  ivory: {
    name: 'ivory',
    base: 'light',
    surface: { baseColor: '#f2f2f5', sidebarColor: '#e9e9ee', surfaceRgb: '246 246 249' },
    text: { tileShadow: 'none' },
    accent: { color: '#2468c4' },
    overlay: { surfaceRgb: '244 244 248', rowRgb: '232 232 238', shadeRgb: '244 244 248' },
  },
  'high-contrast': {
    name: 'high-contrast',
    surface: {
      baseColor: '#000000',
      sidebarColor: '#000000',
      elevatedColor: '#1a1a1a',
      surfaceRgb: '0 0 0',
      line: 'rgba(255,255,255,.3)',
      lineStrong: 'rgba(255,255,255,.45)',
    },
    text: {
      primary: '#ffffff',
      secondary: 'rgba(255,255,255,.8)',
      tertiary: 'rgba(255,255,255,.7)',
    },
    accent: { color: '#4cc3ff' },
    overlay: { surfaceRgb: '0 0 0', rowRgb: '26 26 26', shadeRgb: '0 0 0' },
    semantic: { classScheme: 'frame', semanticScheme: 'high-contrast' },
  },
  colorblind: { name: 'colorblind', semantic: { semanticScheme: 'deuteranopia' } },
  streamer: {
    name: 'streamer',
    overlay: { blur: 0, saturate: 1, chipAlpha: 1, popAlpha: 1 },
  },
  photo: {
    name: 'photo',
    surface: {
      image: { src: 'asset:texture-1.jpg', mask: 0.6, blur: 8, fit: 'cover', position: 'center' },
    },
    overlay: {
      image: { src: 'asset:texture-1.jpg', mask: 0.6, blur: 8, fit: 'cover', position: 'center' },
    },
  },
};

/** 预设强制钳制的悬浮层透明度（§7.3：主播干净 1；高对比 ≥.7；象牙 ≥.55） */
function presetAlphaFloor(preset: string, base: SkinBase): { floor: number; fixed?: number } {
  if (preset === 'streamer') return { floor: 1, fixed: 1 };
  if (preset === 'high-contrast') return { floor: 0.7 };
  return { floor: base === 'light' ? 0.55 : 0.4 };
}

function mergeDeep<T>(target: T, patch: unknown): T {
  if (!patch || typeof patch !== 'object' || Array.isArray(patch)) return target;
  const out = clone(target) as Record<string, unknown>;
  for (const [k, v] of Object.entries(patch as Record<string, unknown>)) {
    const cur = out[k];
    out[k] =
      v &&
      typeof v === 'object' &&
      !Array.isArray(v) &&
      cur &&
      typeof cur === 'object' &&
      !Array.isArray(cur)
        ? mergeDeep(cur, v)
        : v;
  }
  return out as T;
}

/** 内置预设 → 完整 SkinJson */
export function presetSkin(id: string): SkinJson {
  const patch = SKIN_PRESETS[id as PresetId];
  return patch ? mergeDeep(DEFAULT_SKIN, patch) : clone(DEFAULT_SKIN);
}

/* ═══════════════════════ 简单层 → SkinJson ═══════════════════════ */

/** `deriveSimple` 需要的设置切片（避免把整个 AppSettings 拖进 shared） */
export interface SkinSettings {
  skinPreset: string;
  skinBase: SkinBaseSetting;
  skinBgMode: 'color' | 'image';
  skinBgColor: string;
  skinBgImage: string;
  skinBgMask: number;
  skinBgBlur: number;
  skinBgFit: SkinFit;
  skinAccent: string;
  skinClassScheme: ClassScheme;
  skinSemanticScheme: SemanticScheme;
  skinAdvancedJson: string;
}

/**
 * 12 个 `skin*` 设置键的出厂值。
 *
 * 渲染层「恢复默认外观」吃这一份；Rust 宿主 `AppSettings::default`（hm-core types.rs）手抄同值——
 * TS 常量 ↔ 出厂设置夹具由 src/test/sharedModules.test「IR-G3-02 ③」锁，夹具 ↔ Rust 由
 * hm-app 的 settings_compat 锁，改一边另一边就红（原锁 `archive/electron-ts:src/main/test/settingsSchema.test.ts` 已随主进程归档）。
 */
export const SKIN_SETTING_DEFAULTS: SkinSettings = {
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
};

/**
 * 简单层（设置 → 外观）→ SkinJson。
 * 顺序：内置预设打底 → 简单层控件覆盖 → 高级层 JSON 覆盖（§7.1 / §7.8 三层回退的前两层）。
 *
 * @param prefersLight 系统是否偏好浅色，只在 `skinBase === 'auto'` 时用得上。
 *   缺省 false：主进程与纯函数测试没有系统偏好可读，按深色算。
 */
export function deriveSimple(s: SkinSettings, prefersLight = false): SkinJson {
  const skin = presetSkin(s.skinPreset.startsWith('custom:') ? 'slate' : s.skinPreset);
  let base = resolveSkinBase(s.skinBase, prefersLight);
  // 底色与基底必须同档（D2-01）。纯色背景与基底明暗相反时分两种：
  //   · 出厂底色（设置默认 #151517、本预设 / 别的预设在任一侧的默认）= 用户没动过，
  //     让位给基底——否则普通模式点「浅色」只换了调色板、底还是深的，侧栏浅底浅字 1.05:1；
  //   · 用户自己挑的底色 = 明确意图，底色说了算，整套调色板跟着它的明暗走。
  const bgColor = s.skinBgMode === 'color' && isColor(s.skinBgColor) ? s.skinBgColor : '';
  let useBg = !!bgColor;
  const bgTone = bgColor ? toneOf(bgColor) : undefined;
  if (bgTone && bgTone !== base) {
    if (isFactoryBgColor(bgColor)) useBg = false;
    else base = bgTone;
  }
  skin.base = base;
  fitPaletteToBase(skin);
  skin.semantic.classScheme = s.skinClassScheme;
  skin.semantic.semanticScheme = s.skinSemanticScheme;
  if (isColor(s.skinAccent)) skin.accent.color = s.skinAccent;
  // 简单层改强调色时，hover / text 交给派生逻辑重算
  if (isColor(s.skinAccent)) {
    skin.accent.hover = '';
    skin.accent.text = '';
  }
  if (s.skinBgMode === 'color') {
    if (useBg) skin.surface.baseColor = bgColor;
    skin.surface.image = { ...NO_IMAGE };
    skin.overlay.image = { ...NO_IMAGE };
  } else if (s.skinBgImage) {
    const img: SkinImage = {
      src: s.skinBgImage,
      mask: clamp(s.skinBgMask, 0.3, 0.9),
      blur: clamp(s.skinBgBlur, 0, 20),
      fit: s.skinBgFit,
      position: 'center',
    };
    skin.surface.image = { ...img };
    skin.overlay.image = { ...img };
  }
  return skin;
}

function clamp(n: number, min: number, max: number): number {
  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : min;
}

/* ═══════════════════════ 基底与底色同档（D2-01） ═══════════════════════ */

/** 颜色（或 `"r g b"` 三元组）的明暗档：相对亮度 <.5 记深；解析不了返回 undefined */
function toneOf(value: string): SkinBase | undefined {
  const triple = parseRgbTriple(value);
  const c = triple
    ? ((): Rgb => {
        const [r, g, b] = triple.split(' ').map(Number);
        return { r: r!, g: g!, b: b!, a: 1 };
      })()
    : parseColor(value);
  if (!c) return undefined;
  return luminance(c) < 0.5 ? 'dark' : 'light';
}

/** 浅色基底下主窗面积色的 RGB 源（= tokens.css B 段 / 象牙预设） */
const LIGHT_SURFACE_RGB = '246 246 249';

/**
 * 预设里只写了一侧的颜色（「炭墨」的深底、「象牙」的浅底、「高对比」的白字…）在对侧基底下不适用：
 * 回落到默认调色板在该侧的值。面（底 / 侧栏 / 浮起面 / 面积 RGB）要与基底同档，
 * 画在面上的线与文字要与基底反档。成对颜色本来就按基底取，不受影响。
 */
function fitPaletteToBase(skin: SkinJson): void {
  const base = skin.base;
  const def = DEFAULT_SKIN;
  for (const key of ['baseColor', 'sidebarColor', 'elevatedColor'] as const) {
    const tone = toneOf(resolveColor(skin.surface[key], base, ''));
    if (tone && tone !== base) skin.surface[key] = clone(def.surface[key]);
  }
  // 单值的线色 / 字色只适合另一侧（如 ink 的浅字 #f7f7f5、炭金的暖白细线）：主窗这一侧让位给
  // 默认，另一侧保留原值——舞台格恒深（stageVars 按深色支取色），整套替换会让同一预设的
  // 舞台色随基底变（O-06）
  const other: SkinBase = base === 'light' ? 'dark' : 'light';
  const fitOtherSide = (cur: SkinColor, dflt: SkinColor): SkinColor =>
    typeof cur === 'string' && cur
      ? { [base]: resolveColor(dflt, base, ''), [other]: cur }
      : clone(dflt);
  for (const key of ['line', 'lineStrong'] as const) {
    if (toneOf(resolveColor(skin.surface[key], base, '')) === base)
      skin.surface[key] = fitOtherSide(skin.surface[key], def.surface[key]);
  }
  for (const key of ['primary', 'secondary', 'tertiary'] as const) {
    if (toneOf(resolveColor(skin.text[key], base, '')) === base)
      skin.text[key] = fitOtherSide(skin.text[key], def.text[key]);
  }
  const rgbTone = toneOf(skin.surface.surfaceRgb);
  if (rgbTone && rgbTone !== base)
    skin.surface.surfaceRgb = base === 'light' ? LIGHT_SURFACE_RGB : def.surface.surfaceRgb;
}

/** 出厂底色集合（小写 #rrggbb）：设置默认值 + 每个内置预设在两侧的默认底色 */
let factoryBgColors: Set<string> | undefined;

/**
 * 这个背景色是不是「出厂的」——设置默认 `#151517`，或任一内置预设在任一侧的默认底色。
 * 用户没动过背景色时它只是某一侧的默认，基底换了就该让位（D2-01）。
 */
export function isFactoryBgColor(color: string): boolean {
  if (!factoryBgColors) {
    const set = new Set<string>();
    const add = (v: unknown): void => {
      const c = parseColor(v);
      if (c) set.add(rgbToHex(c));
    };
    add(SKIN_SETTING_DEFAULTS.skinBgColor);
    for (const id of PRESET_IDS) {
      const bc = presetSkin(id).surface.baseColor;
      if (typeof bc === 'string') add(bc);
      else {
        add(bc.dark);
        add(bc.light);
      }
    }
    factoryBgColors = set;
  }
  const c = parseColor(color);
  return !!c && c.a >= 1 && factoryBgColors.has(rgbToHex(c));
}

/** 某预设在某基底下的出厂底色（预设只写了对侧的底色时回落到默认调色板的该侧） */
export function presetBgColor(preset: string, base: SkinBase): string {
  const skin = presetSkin(preset.startsWith('custom:') ? 'slate' : preset);
  skin.base = base;
  fitPaletteToBase(skin);
  return resolveColor(skin.surface.baseColor, base, SKIN_SETTING_DEFAULTS.skinBgColor);
}

/**
 * 设置页切「基底」时一并要写的键（D2-01）：当前背景色与新基底明暗相反时，像 presetPatch
 * 一样连同背景色一起写成该预设在新基底下的底色——否则取色器回显的还是另一侧的颜色，
 * 用户自选的对侧底色又会按「底色说了算」把这次点击架空。`auto` 按点下时的系统偏好落档。
 */
export function baseSwitchPatch(
  s: SkinSettings,
  next: SkinBaseSetting,
  prefersLight = false,
): Partial<SkinSettings> {
  const patch: Partial<SkinSettings> = { skinBase: next };
  const base = resolveSkinBase(next, prefersLight);
  const tone = isColor(s.skinBgColor) ? toneOf(s.skinBgColor) : undefined;
  if (tone && tone !== base) patch.skinBgColor = presetBgColor(s.skinPreset, base);
  return patch;
}

/* ═══════════════════════ 校验 ═══════════════════════ */

/** UTF-8 字节数：shared 层同时给渲染进程与主进程用，不能依赖 Node 的 Buffer */
export function utf8Bytes(s: string): number {
  let n = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0) ?? 0;
    n += c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
  }
  return n;
}

const IMAGE_SRC_ASSET = /^asset:[A-Za-z0-9._-]{1,64}\.(?:png|jpg|jpeg|webp)$/;
const MAX_DATA_URI_BYTES = 48 * 1024;
export const MAX_SKIN_JSON_BYTES = 64 * 1024;

/** v1 明确不接受的键（出现即忽略 + warn） */
const SEMANTIC_REJECTED = ['classColors', 'rarity', 'quality', 'cost', 'result', 'runes'];

function pickColor(raw: unknown, base: SkinBase): string | undefined {
  if (typeof raw === 'string') return isColor(raw) ? raw : undefined;
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    const pair = raw as { dark?: unknown; light?: unknown };
    const v = base === 'light' ? (pair.light ?? pair.dark) : (pair.dark ?? pair.light);
    return typeof v === 'string' && isColor(v) ? v : undefined;
  }
  return undefined;
}

/** 取最终生效的颜色字符串（SkinColor → string），非法时用 fallback */
export function resolveColor(c: SkinColor | '', base: SkinBase, fallback: string): string {
  return pickColor(c, base) ?? fallback;
}

function countUnknown(raw: unknown, ref: unknown): number {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return 0;
  if (!ref || typeof ref !== 'object') return 0;
  let n = 0;
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (!Object.prototype.hasOwnProperty.call(ref, k)) {
      n += 1;
      continue;
    }
    n += countUnknown(v, (ref as Record<string, unknown>)[k]);
  }
  return n;
}

function validImage(
  raw: unknown,
  fallback: SkinImage,
  errors: SkinIssue[],
  path: string,
): SkinImage {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return { ...fallback };
  const o = raw as Record<string, unknown>;
  const out: SkinImage = { ...fallback };
  if (typeof o.src === 'string' && o.src) {
    const src = o.src.trim();
    const ok =
      IMAGE_SRC_ASSET.test(src) ||
      (src.startsWith('file://') && src.includes('/skins/') && !src.includes('..')) ||
      (src.startsWith('data:image/') && utf8Bytes(src) <= MAX_DATA_URI_BYTES);
    if (ok) out.src = src;
    else errors.push(issue('imageSrc', { path: `${path}.src` }));
  }
  if (typeof o.mask === 'number') out.mask = clamp(o.mask, 0.3, 0.9);
  if (typeof o.blur === 'number') out.blur = clamp(o.blur, 0, 20);
  if (o.fit === 'cover' || o.fit === 'contain' || o.fit === 'tile') out.fit = o.fit;
  if (typeof o.position === 'string' && /^[a-z0-9 %.-]{1,32}$/i.test(o.position))
    out.position = o.position;
  return out;
}

/**
 * 高级层 JSON 校验（§7.2 / §7.8）。
 * 三层回退：字段非法 → 回该字段默认；对比不足 → 同色相 L±20 → 回默认；
 * schemaVersion 高于当前 → 整份拒绝。
 */
export function validateSkin(
  input: unknown,
  fallbackSkin: SkinJson = DEFAULT_SKIN,
): SkinValidation {
  const warnings: SkinIssue[] = [];
  const errors: SkinIssue[] = [];
  let raw: unknown = input;
  if (typeof input === 'string') {
    if (utf8Bytes(input) > MAX_SKIN_JSON_BYTES) {
      return fail(issue('tooLarge', { kb: MAX_SKIN_JSON_BYTES / 1024 }));
    }
    try {
      raw = JSON.parse(input.trim() || '{}');
    } catch (e) {
      // 引擎的解析错误原文（位置 / 行列）作参数带出，由模板决定怎么拼
      return fail(issue('jsonParse', { why: (e as Error).message }));
    }
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return fail(issue('notObject'));

  const o = raw as Record<string, unknown>;
  if (o.schemaVersion !== undefined) {
    if (
      typeof o.schemaVersion !== 'number' ||
      !Number.isInteger(o.schemaVersion) ||
      o.schemaVersion < 1
    ) {
      return fail(issue('schemaVersionInvalid'));
    }
    if (o.schemaVersion > SKIN_SCHEMA_VERSION) {
      return fail(issue('schemaVersionTooNew', { v: o.schemaVersion, max: SKIN_SCHEMA_VERSION }));
    }
  }

  const skin = clone(fallbackSkin);
  skin.schemaVersion = SKIN_SCHEMA_VERSION;
  if (typeof o.name === 'string' && o.name.length <= 64) skin.name = o.name;
  if (typeof o.description === 'string' && o.description.length <= 200)
    skin.description = o.description;
  if (o.base === 'dark' || o.base === 'light') skin.base = o.base;
  const base = skin.base;

  const colorField = (raw2: unknown, path: string, apply: (v: SkinColor) => void): void => {
    if (raw2 === undefined) return;
    if (pickColor(raw2, base) === undefined) {
      errors.push(issue('badColor', { path }));
      return;
    }
    apply(raw2 as SkinColor);
  };

  /* ---- surface ---- */
  const surface = (o.surface ?? {}) as Record<string, unknown>;
  colorField(surface.baseColor, 'surface.baseColor', (v) => (skin.surface.baseColor = v));
  colorField(surface.sidebarColor, 'surface.sidebarColor', (v) => (skin.surface.sidebarColor = v));
  colorField(
    surface.elevatedColor,
    'surface.elevatedColor',
    (v) => (skin.surface.elevatedColor = v),
  );
  colorField(surface.line, 'surface.line', (v) => (skin.surface.line = v));
  colorField(surface.lineStrong, 'surface.lineStrong', (v) => (skin.surface.lineStrong = v));
  if (surface.surfaceRgb !== undefined) {
    const t = parseRgbTriple(surface.surfaceRgb);
    if (t) skin.surface.surfaceRgb = t;
    else errors.push(issue('badRgbTriple', { path: 'surface.surfaceRgb' }));
  }
  skin.surface.image = validImage(surface.image, skin.surface.image, errors, 'surface.image');

  /* ---- text ---- */
  const text = (o.text ?? {}) as Record<string, unknown>;
  colorField(text.primary, 'text.primary', (v) => (skin.text.primary = v));
  colorField(text.secondary, 'text.secondary', (v) => (skin.text.secondary = v));
  colorField(text.tertiary, 'text.tertiary', (v) => (skin.text.tertiary = v));
  colorField(text.onTile, 'text.onTile', (v) => (skin.text.onTile = v));
  if (text.tileShadow === 'auto' || text.tileShadow === 'none')
    skin.text.tileShadow = text.tileShadow;

  /* ---- accent ---- */
  const accent = (o.accent ?? {}) as Record<string, unknown>;
  colorField(accent.color, 'accent.color', (v) => (skin.accent.color = v));
  colorField(accent.hover, 'accent.hover', (v) => (skin.accent.hover = v));
  colorField(accent.text, 'accent.text', (v) => (skin.accent.text = v));
  if (typeof accent.softPct === 'number') skin.accent.softPct = clamp(accent.softPct, 4, 40);
  if (typeof accent.linePct === 'number') skin.accent.linePct = clamp(accent.linePct, 10, 80);

  /* ---- status ---- */
  const status = (o.status ?? {}) as Record<string, unknown>;
  for (const key of ['ok', 'warn', 'err', 'info', 'sample', 'unknown'] as const) {
    colorField(
      status[key],
      `status.${key}`,
      (v) => ((skin.status as Record<string, SkinColor>)[key] = v),
    );
  }

  /* ---- overlay ---- */
  const overlay = (o.overlay ?? {}) as Record<string, unknown>;
  for (const key of ['surfaceRgb', 'rowRgb', 'shadeRgb'] as const) {
    if (overlay[key] === undefined) continue;
    const t = parseRgbTriple(overlay[key]);
    if (t) skin.overlay[key] = t;
    else errors.push(issue('badRgbTriple', { path: `overlay.${key}` }));
  }
  if (typeof overlay.blur === 'number') skin.overlay.blur = clamp(overlay.blur, 0, 40);
  if (typeof overlay.saturate === 'number') skin.overlay.saturate = clamp(overlay.saturate, 0.5, 2);
  if (typeof overlay.chipAlpha === 'number')
    skin.overlay.chipAlpha = clamp(overlay.chipAlpha, 0.3, 1);
  if (typeof overlay.popAlpha === 'number') skin.overlay.popAlpha = clamp(overlay.popAlpha, 0.6, 1);
  if (overlay.stageBg !== undefined) {
    if (isColor(overlay.stageBg)) skin.overlay.stageBg = String(overlay.stageBg);
    else errors.push(issue('badColor', { path: 'overlay.stageBg' }));
  }
  if (overlay.maskBg !== undefined) {
    const c = parseColor(overlay.maskBg);
    // §3.9 硬拒绝：主播遮罩 alpha 恒 1，任何层不可覆盖
    if (!c) errors.push(issue('badColor', { path: 'overlay.maskBg' }));
    else if (c.a < 1) errors.push(issue('maskOpaque'));
    else skin.overlay.maskBg = String(overlay.maskBg);
  }
  if (overlay.glassMinAlpha !== undefined) {
    warnings.push(issue('glassMinAlpha'));
  }
  skin.overlay.image = validImage(overlay.image, skin.overlay.image, errors, 'overlay.image');

  /* ---- shape / motion ---- */
  const shape = (o.shape ?? {}) as Record<string, unknown>;
  for (const key of ['radiusXs', 'radiusSm', 'radiusMd', 'radiusLg', 'radiusPanel'] as const) {
    if (typeof shape[key] === 'number') skin.shape[key] = clamp(shape[key] as number, 0, 24);
  }
  const motion = (o.motion ?? {}) as Record<string, unknown>;
  if (typeof motion.fast === 'number') skin.motion.fast = clamp(motion.fast, 0, 400);
  if (typeof motion.base === 'number') skin.motion.base = clamp(motion.base, 0, 400);
  // motion.reduce 只能加严：false → true 可以，true → false 不行
  if (motion.reduce === true) skin.motion.reduce = true;
  else if (motion.reduce === false && fallbackSkin.motion.reduce) {
    warnings.push(issue('motionReduce'));
  }

  /* ---- semantic（v1 只接受两个枚举） ---- */
  const semantic = (o.semantic ?? {}) as Record<string, unknown>;
  if (semantic.classScheme === 'wow' || semantic.classScheme === 'frame') {
    skin.semantic.classScheme = semantic.classScheme;
  } else if (semantic.classScheme !== undefined) {
    warnings.push(issue('classScheme'));
  }
  if (typeof semantic.semanticScheme === 'string' && semantic.semanticScheme in SEMANTIC_SCHEMES) {
    skin.semantic.semanticScheme = semantic.semanticScheme as SemanticScheme;
  } else if (semantic.semanticScheme !== undefined) {
    warnings.push(issue('semanticScheme'));
  }
  if (SEMANTIC_REJECTED.some((k) => k in semantic)) {
    warnings.push(issue('v1SemanticOnly'));
  }

  const unknownKeys = countUnknown(raw, DEFAULT_SKIN);
  if (unknownKeys) warnings.push(issue('unknownKeys', { n: unknownKeys }));

  const tokens = skinToCssVars(skin, 'main', { warnings });
  return { ok: errors.length === 0, skin, tokens, warnings, errors, unknownKeys };

  function fail(err: SkinIssue): SkinValidation {
    return {
      ok: false,
      skin: clone(fallbackSkin),
      tokens: skinToCssVars(fallbackSkin, 'main'),
      warnings,
      errors: [...errors, err],
      unknownKeys: 0,
    };
  }
}

/* ═══════════════════════ SkinJson → --hm-* ═══════════════════════ */

interface SkinVarsOptions {
  /** 收集回退 / 守卫产生的提示（§7.8 回退原因行） */
  warnings?: SkinIssue[];
}

/** 语义 token 的 -text 派生：朝对比度更高的方向提亮 / 压暗直到 ≥7:1 或到头 */
function textVariant(color: Rgb, bg: Rgb): string {
  const wantLight = luminance(bg) < 0.5;
  let cur = color;
  for (let i = 0; i < 6 && contrast(cur, bg) < 7; i += 1)
    cur = adjustLightness(cur, wantLight, 0.08);
  return rgbToHex(cur);
}

/** 实底填充上压的字色（tokens.css `--hm-text-on-accent`，两种基底都是白） */
const ON_ACCENT: Rgb = { r: 255, g: 255, b: 255, a: 1 };
/** AA 正文门槛：primary 按钮 13px 字不是大字号，按 4.5:1 算 */
export const FILL_MIN_CONTRAST = 4.5;

/**
 * accent → 实底填充色（UI-08）：同色相往深推，直到白字 ≥4.5:1 或到头。
 * accent 本身够深（浅色基底的 #2468c4）就原样用。
 */
function fillVariant(color: Rgb): Rgb {
  // 按落盘后的十六进制值判定：取整可能把 4.50 抹成 4.49
  const snap = (c: Rgb): Rgb => parseColor(rgbToHex(c)) ?? c;
  let cur = snap(color);
  for (let i = 0; i < 40 && contrast(ON_ACCENT, cur) < FILL_MIN_CONTRAST; i += 1)
    cur = snap(adjustLightness(cur, false, 0.01));
  return cur;
}

/**
 * tokens.css A / B 段里不经 JS 注入的两种薄叠加层：卡片（`--hm-surface-1`）与输入框凹底
 * （`--hm-surface-3`）。文字最常压在它们上面，AA 护栏按「底 + 这一层」核算；第一项（卡片）
 * 另按「卡片里再叠一层卡片」再算一次（IR2-E-03，见 skinToCssVars 的主窗护栏）。
 */
const THIN_LAYERS: Record<SkinBase, Rgb[]> = {
  dark: [
    { r: 255, g: 255, b: 255, a: 0.045 },
    { r: 0, g: 0, b: 0, a: 0.28 },
  ],
  light: [
    { r: 0, g: 0, b: 0, a: 0.035 },
    { r: 0, g: 0, b: 0, a: 0.05 },
  ],
};

/** 半透明文字在最难的一层底上 <4.5:1 时逐档（.02）加 alpha，最多加到不透明 */
function ensureAaAlpha(value: string, layers: Rgb[]): string {
  const c = parseColor(value);
  if (!c || c.a >= 1) return value;
  const worst = (a: number): number => Math.min(...layers.map((bg) => contrast({ ...c, a }, bg)));
  if (worst(c.a) >= FILL_MIN_CONTRAST) return value;
  let a = c.a;
  while (a < 1 && worst(a) < FILL_MIN_CONTRAST) a = Math.min(1, Math.round((a + 0.02) * 100) / 100);
  return `rgba(${c.r},${c.g},${c.b},${String(a).replace(/^0\./, '.')})`;
}

/** 对比度兜底（§7.2）：<3:1 时同色相 L±20，仍不足回默认 */
function ensureContrast(
  value: string,
  bg: Rgb,
  fallback: string,
  path: string,
  warnings: SkinIssue[] | undefined,
  fixed: { n: number },
): string {
  const c = parseColor(value);
  if (!c) return fallback;
  if (contrast(c, bg) >= 3) return value;
  const lifted = adjustLightness(c, luminance(bg) < 0.5, 0.2);
  if (contrast(lifted, bg) >= 3) {
    fixed.n += 1;
    return rgbToHex(lifted);
  }
  warnings?.push(issue('contrastFallback', { path }));
  return fallback;
}

/** 非文本（图标 / 细线 / 折线）的对比度门槛（WCAG 1.4.11） */
const NON_TEXT_MIN_CONTRAST = 3;

/**
 * 主窗里 accent 当图标 / 细线用时压着的两种薄叠加层（tokens.css A / B 段静态值，不经 JS 注入）：
 * 侧栏当前项（`--hm-surface-active`）与卡片（`--hm-surface-1`）。
 */
const ACCENT_FACE_LAYERS: Record<SkinBase, { active: Rgb; card: Rgb }> = {
  dark: {
    active: { r: 255, g: 255, b: 255, a: 0.12 },
    card: { r: 255, g: 255, b: 255, a: 0.045 },
  },
  light: {
    active: { r: 0, g: 0, b: 0, a: 0.09 },
    card: { r: 0, g: 0, b: 0, a: 0.035 },
  },
};

/**
 * 图标 / 细线色在一组承载面上都 ≥3:1（IR2-E-06）：不够时同色相逐档（L ±.02）朝远离这组面的方向走，
 * 按落盘后的十六进制判定（同 fillVariant）；走到明度边界仍不够就停在边界。承载面第一项定方向。
 */
function ensureNonTextOnFaces(value: string, faces: readonly Rgb[]): string {
  const c = parseColor(value);
  const first = faces[0];
  if (!c || !first) return value;
  const snap = (x: Rgb): Rgb => parseColor(rgbToHex(x)) ?? x;
  const worst = (x: Rgb): number => Math.min(...faces.map((f) => contrast(x, f)));
  let cur = snap({ ...c, a: 1 });
  if (worst(cur) >= NON_TEXT_MIN_CONTRAST) return value;
  const towardsLight = luminance(first) < 0.5;
  for (let i = 0; i < 48 && worst(cur) < NON_TEXT_MIN_CONTRAST; i += 1)
    cur = snap(adjustLightness(cur, towardsLight, 0.02));
  return rgbToHex(cur);
}

/** 舞台格上会用到的语义状态（info 走 accent，舞台上没有） */
export const STAGE_STATUS_NAMES = ['ok', 'warn', 'err', 'sample', 'unknown'] as const;

const GAME_GRAY: Rgb = { r: 128, g: 128, b: 128, a: 1 };

/**
 * `--hm-stage-*`：舞台格（固定 --hm-stage-bg）上的文字 / 语义色 / 细线。
 *
 * 舞台底是半透明的，背后是游戏画面：明暗按「叠在中灰上」判。皮肤与舞台同向时直接抄
 * `current` 里已算好的那套（深色皮肤零变化）；反向时按同向皮肤的口径重算一套。
 * 对比度门槛由 skin.test.ts 按黑 / 灰 / 白三种游戏像素垫底核算。
 */
function stageVars(
  skin: SkinJson,
  textBase: SkinBase,
  current: Record<string, string>,
  sem: {
    scheme: { ok: string; err: string; sample: string; warn?: string };
    isDefaultScheme: boolean;
    amberWarn: boolean;
  },
): Record<string, string> {
  const def = DEFAULT_SKIN;
  const out: Record<string, string> = {};
  const stage = parseColor(skin.overlay.stageBg) ?? { r: 12, g: 12, b: 16, a: 0.82 };
  const stageBase: SkinBase = luminance(over(stage, GAME_GRAY)) < 0.5 ? 'dark' : 'light';
  // 调色板与文字都已是舞台这一侧（深色皮肤）才整套照抄；「基底浅 + 背景深」这类混搭下
  // 状态色取的是浅色支，照抄会把 1.1:1 的那种组合原样带上舞台
  if (skin.base === stageBase && textBase === stageBase) {
    for (const key of ['text', 'text-2', 'text-3', 'line'])
      out[`--hm-stage-${key}`] = current[`--hm-${key}`]!;
    for (const name of STAGE_STATUS_NAMES)
      for (const suffix of ['', '-text', '-line'])
        out[`--hm-stage-${name}${suffix}`] = current[`--hm-${name}${suffix}`]!;
    return out;
  }
  // 派生口径与同向皮肤的悬浮层完全一样（深：出厂悬浮层底 15 16 22；浅：244 244 248）——
  // 浅色皮肤下的舞台因此与深色皮肤下的舞台同色，正是 O-06「舞台格深底不变 · 白字不变」
  const [pr, pg, pb] = (stageBase === 'dark' ? def.overlay.surfaceRgb : '244 244 248')
    .split(' ')
    .map(Number);
  const bg: Rgb = { r: pr ?? 15, g: pg ?? 16, b: pb ?? 22, a: 1 };
  // 舞台这套只是局部重映射：兜底提亮不进「已自动提亮 n 个颜色」的提示，也不进回退原因
  const scratch = { n: 0 };
  const text = (key: 'primary' | 'secondary' | 'tertiary', fallback: string): string => {
    const dflt = resolveColor(def.text[key], stageBase, fallback);
    return ensureContrast(
      resolveColor(skin.text[key], stageBase, dflt),
      bg,
      dflt,
      `stage.${key}`,
      undefined,
      scratch,
    );
  };
  out['--hm-stage-text'] = text('primary', '#f2f2f4');
  out['--hm-stage-text-2'] = text('secondary', 'rgba(242,242,244,.64)');
  out['--hm-stage-text-3'] = text('tertiary', 'rgba(242,242,244,.5)');
  out['--hm-stage-line'] = resolveColor(
    skin.surface.line,
    stageBase,
    resolveColor(def.surface.line, stageBase, 'rgba(255,255,255,.08)'),
  );
  const raw = (name: (typeof STAGE_STATUS_NAMES)[number]): string => {
    if (name === 'warn') {
      if (sem.amberWarn) return WARN_AMBER_FALLBACK;
      return (
        sem.scheme.warn ??
        resolveColor(skin.status.warn, stageBase, resolveColor(def.status.warn, stageBase, ''))
      );
    }
    if (name === 'unknown') {
      return resolveColor(
        skin.status.unknown,
        stageBase,
        resolveColor(def.status.unknown, stageBase, '#8a93a8'),
      );
    }
    if (!sem.isDefaultScheme) return sem.scheme[name];
    return resolveColor(
      skin.status[name],
      stageBase,
      resolveColor(def.status[name], stageBase, sem.scheme[name]),
    );
  };
  for (const name of STAGE_STATUS_NAMES) {
    const r = raw(name);
    const value = ensureContrast(r, bg, r, `stage.${name}`, undefined, scratch);
    const rgb = parseColor(value) ?? { r: 128, g: 128, b: 128, a: 1 };
    out[`--hm-stage-${name}`] = value;
    out[`--hm-stage-${name}-text`] =
      name === 'warn' && sem.amberWarn ? WARN_AMBER_FALLBACK_TEXT : textVariant(rgb, bg);
    out[`--hm-stage-${name}-line`] = `color-mix(in srgb, ${value} 45%, transparent)`;
  }
  return out;
}

/**
 * 真实底色的明暗档（IR-E2-06）。高级层 JSON 可能写出「浅基底 + 深底色」（`base:'light'`
 * 但 `surface.baseColor` 是深色）这类名义与实际不同档的组合——`skin.base` 只是调色板挑的
 * 是哪一套（名义），真正画在屏上的底色是 `--hm-base`（`surface.baseColor` 解出来那个）。
 * `skinToCssVars` 内部算 `surfBase` 就是这个口径，这里单独导出，好让宿主注入器
 * （renderer/src/skin.ts）决定 `data-base` / `color-scheme` 时也按真实底色走，而不是
 * 直接拿名义 `skin.base` ——否则薄叠加层（`--hm-surface-1` / `--hm-track` 等，只随
 * `html[data-base]` 切换、不进 `skinToCssVars` 的内联输出）会跟真实底色的明暗对不上。
 */
export function resolvedSurfaceTone(skin: SkinJson): SkinBase {
  const base = skin.base;
  const baseColor = resolveColor(
    skin.surface.baseColor,
    base,
    resolveColor(DEFAULT_SKIN.surface.baseColor, base, '#151517'),
  );
  const bgRgb = parseColor(baseColor) ?? { r: 21, g: 21, b: 23, a: 1 };
  return luminance(bgRgb) < 0.5 ? 'dark' : 'light';
}

/**
 * 卡图行（tile）所在面板面的明暗档（IR-H2-02-r2）。
 *
 * 卡图行的「浅面配方」——白字卡名垫 55% 黑底片、行态卡名垫面板面色底片、未知宝石「?」改白字——
 * 原先只挂在 `html[data-base='light']` 上，而 `data-base` 看的是**主窗底色**（resolvedSurfaceTone）。
 * 悬浮层 / 独立面板窗里卡图行压的是面板面 `overlay.surfaceRgb`，它可以与主窗底色不同档：
 * 「象牙」预设配深色基底（含「跟随系统」+ 系统深色）时，fitPaletteToBase 只把主窗底色翻回深色，
 * 面板面仍是 244 244 248——白字卡名压浅色名牌区只有 1.22:1，全屏层与独立窗同样不可读。
 *
 * 主窗：与 data-base 同口径（卡组页 / 竞技场参考的卡图行就压在主窗底色上）；
 * 悬浮层 / 独立面板窗：面板面 RGB 的明暗。宿主注入器把它写成 `html[data-tile-tone]`，
 * tokens.css 的浅面配方同时认 `data-base='light'` 与 `data-tile-tone='light'`（两者取并集：
 * 「浅基底 + 深面板」的石板浅色维持原样，不因面板面是深色而撤掉底片）。
 *
 * IR2-F-01 起它也是悬浮层宿主「面板面明暗」的唯一判据：skinToCssVars 的浮起面 / 线按它取，
 * tokens.css `html[data-host='overlay'][data-tile-tone]` 两块按它切不进内联表的面板令牌
 * （--hm-mark、薄叠加层、光晕、color-scheme）。
 */
export function tileSurfaceTone(skin: SkinJson, host: SkinHost): SkinBase {
  if (host === 'main') return resolvedSurfaceTone(skin);
  return toneOf(skin.overlay.surfaceRgb) ?? resolvedSurfaceTone(skin);
}

/**
 * SkinJson → `--hm-*` 表。
 * `host` 决定表面 RGB 与底图层取主窗还是悬浮层的那一份；`solo` 与 `overlay` 同表，
 * 区别只在调用方是否额外钳 `--panel-alpha`（§7.7）。
 */
export function skinToCssVars(
  skin: SkinJson,
  host: SkinHost = 'main',
  opts: SkinVarsOptions = {},
): Record<string, string> {
  const warnings = opts.warnings;
  const base = skin.base;
  const light = base === 'light';
  const def = DEFAULT_SKIN;
  const out: Record<string, string> = {};
  const fixed = { n: 0 };

  /* ---- 基底 ---- */
  const baseColor = resolveColor(
    skin.surface.baseColor,
    base,
    resolveColor(def.surface.baseColor, base, '#151517'),
  );
  const bgRgb = parseColor(baseColor) ?? { r: 21, g: 21, b: 23, a: 1 };
  out['--hm-base'] = baseColor;
  /* 侧栏 / 浮起面（页头、菜单、modal）/ 线一律按**真实底色的明暗**取（D2-01）：简单层已由
     deriveSimple 保证底色与基底同档，这里兜高级层 JSON 写出「浅基底 + 深底色」这类组合——
     否则侧栏还是浅色调色板，而文字（见下）已按深底取了浅色，浅底浅字 1.05:1。
     面与底色不同档、线与底色同档时回落到默认调色板在该侧的值。 */
  const surfBase: SkinBase = luminance(bgRgb) < 0.5 ? 'dark' : 'light';
  /* 浮起面与线画在哪个面上，就按哪个面的明暗取（IR2-F-01）。主窗：主窗底色（surfBase）。
     悬浮层 / 独立面板窗：工具弹层的选中档、校准标签、面板发丝线都画在面板面 overlay.surfaceRgb 上，
     判据与 `html[data-tile-tone]` 同源（tileSurfaceTone），不另立一套。此前一律按主窗底色：
     石板 + 浅色基底（含跟随系统 + 系统浅色）时悬浮层拿到浅色浮起面 #fff，压按面板面取的浅色正文
     只有 1.12:1；象牙 + 深色基底反过来是深面压深字。侧栏只在主窗出现，仍按主窗底色。 */
  const paintBase: SkinBase = host === 'main' ? surfBase : tileSurfaceTone(skin, host);
  const surfaceOf = (
    c: SkinColor,
    fallback: SkinColor,
    lineLike: boolean,
    on: SkinBase = surfBase,
  ): string => {
    const v = resolveColor(c, on, '');
    const tone = v ? toneOf(v) : undefined;
    const fits = tone !== undefined && (lineLike ? tone !== on : tone === on);
    return fits ? v : resolveColor(fallback, on, baseColor);
  };
  out['--hm-base-sidebar'] = surfaceOf(
    skin.surface.sidebarColor || baseColor,
    def.surface.sidebarColor,
    false,
  );
  out['--hm-base-elevated'] = surfaceOf(
    skin.surface.elevatedColor,
    def.surface.elevatedColor,
    false,
    paintBase,
  );
  out['--hm-line'] = surfaceOf(skin.surface.line, def.surface.line, true, paintBase);
  out['--hm-line-strong'] = surfaceOf(
    skin.surface.lineStrong,
    def.surface.lineStrong,
    true,
    paintBase,
  );

  /* ---- 表面 RGB：主窗用 surface.surfaceRgb，悬浮层 / solo 用 overlay.surfaceRgb ---- */
  const surfaceRgb = host === 'main' ? skin.surface.surfaceRgb : skin.overlay.surfaceRgb;
  out['--hm-surface-rgb'] = surfaceRgb;
  out['--hm-row-rgb'] = skin.overlay.rowRgb;
  out['--hm-shade-rgb'] = skin.overlay.shadeRgb;
  /** 悬浮层对比底：面积色叠在它上面时用来算对比度 */
  const overlayBg = ((): Rgb => {
    const [r, g, b] = skin.overlay.surfaceRgb.split(' ').map(Number);
    return { r: r ?? 15, g: g ?? 16, b: b ?? 22, a: 1 };
  })();
  const contrastBg = host === 'main' ? bgRgb : overlayBg;

  /* ---- 文字 ----
     三个文字令牌一律按**真实底色的明暗**取，而不是按名义 base。

     为什么：`base` 只是调色板的名字，真正画在屏上的底色是 `--hm-base`，它可能被
     自定义纯色背景压过——而 `skinBgColor` 的默认值就是深色 `#151517`、`skinBgMode`
     默认又是 'color'。于是「基底 = 浅色」的常规路径会得到「深底 + 浅色调色板文字」：
     `--hm-text` 有 ensureContrast 兜底还在，`--hm-text-2/-3` 没有，rgba(28,28,30) 压在
     #151517 上只有约 1.05:1 —— 真机上表现为「浅色模式下所有菜单项都不见了」。

     底色是深的就取深底那套文字，反之亦然；用户的「基底」选择仍然决定其余一切。 */
  const textBase: SkinBase = luminance(contrastBg) < 0.5 ? 'dark' : 'light';
  out['--hm-text'] = ensureContrast(
    resolveColor(skin.text.primary, textBase, resolveColor(def.text.primary, textBase, '#f2f2f4')),
    contrastBg,
    resolveColor(def.text.primary, textBase, '#f2f2f4'),
    'text.primary',
    warnings,
    fixed,
  );
  // 次要 / 三级文字同样过一遍对比度兜底：它们此前是全表唯一没有护栏的文字令牌
  out['--hm-text-2'] = ensureContrast(
    resolveColor(skin.text.secondary, textBase, resolveColor(def.text.secondary, textBase, '')),
    contrastBg,
    resolveColor(def.text.secondary, textBase, ''),
    'text.secondary',
    warnings,
    fixed,
  );
  out['--hm-text-3'] = ensureContrast(
    resolveColor(skin.text.tertiary, textBase, resolveColor(def.text.tertiary, textBase, '')),
    contrastBg,
    resolveColor(def.text.tertiary, textBase, ''),
    'text.tertiary',
    warnings,
    fixed,
  );
  // 主窗二 / 三级字的 AA 护栏（D1-08 / D2-01）：11px 标注、表头、指标标签都用它们，
  // 叠在侧栏 / 卡片 / 输入框上也要 ≥4.5:1。半透明字不够时逐档加 alpha——自定义底色
  // （如偏亮的深绿 #1e2a1e）下 .5 的三级字只剩 4.16:1。悬浮层压在游戏画面上，另由 UI-07 定数。
  if (host === 'main') {
    const layers = [bgRgb, parseColor(out['--hm-base-sidebar']) ?? bgRgb];
    const thinLayers = THIN_LAYERS[light ? 'light' : 'dark'];
    for (const thin of thinLayers) layers.push(over(thin, bgRgb));
    // 卡片里再叠一层卡片（战绩 / 对局详情的指标小卡、组卡器过滤区、竞技场摘要块）：每叠一层
    // --hm-surface-1 底色就抬一档，深色出厂三级字 .5 到这一层只剩 4.39:1（IR2-E-03）
    const card = thinLayers[0];
    if (card) layers.push(over(card, over(card, bgRgb)));
    for (const key of ['--hm-text-2', '--hm-text-3'] as const)
      out[key] = ensureAaAlpha(out[key]!, layers);
  }
  out['--hm-text-on-tile'] = resolveColor(skin.text.onTile, base, '#ffffff');
  const noShadow = skin.text.tileShadow === 'none' || light;
  out['--hm-text-shadow'] = noShadow ? 'none' : '0 1px 1px rgba(0,0,0,.85), 0 0 2px rgba(0,0,0,.6)';
  out['--hm-gem-text-shadow'] = light
    ? '0 1px 0 #3a3a3c, 0 -1px 0 #3a3a3c, 1px 0 0 #3a3a3c, -1px 0 0 #3a3a3c'
    : out['--hm-text-shadow'];
  // 底片的**值**要覆盖浅面配方可能生效的全部情形（名义浅色、主窗底色是浅的、卡图行所在面板面是浅的），
  // 挂不挂由 tokens.css 按 data-base / data-tile-tone 决定（IR-H2-02-r2：象牙 + 深色基底时面板是浅面，
  // 此前这里按名义 base 给了 transparent，底片规则即便命中也是空的）
  out['--hm-tile-text-bg'] =
    light || surfBase === 'light' || tileSurfaceTone(skin, host) === 'light'
      ? 'rgba(0,0,0,.55)'
      : 'transparent';

  /* ---- 语义方案（先定 ok / err / sample / warn，accent 守卫要用） ---- */
  const scheme = SEMANTIC_SCHEMES[skin.semantic.semanticScheme] ?? SEMANTIC_SCHEMES.default;
  const isDefaultScheme = skin.semantic.semanticScheme === 'default';
  const statusOf = (key: 'ok' | 'err' | 'sample', schemeValue: string): string => {
    // 非 default 方案下，方案值优先于 skin.status（色盲方案的意义就是强制换色）
    if (!isDefaultScheme) return schemeValue;
    return resolveColor(skin.status[key], base, resolveColor(def.status[key], base, schemeValue));
  };
  const ok = statusOf('ok', scheme.ok);
  const err = statusOf('err', scheme.err);
  const sample = statusOf('sample', scheme.sample);
  let warn =
    scheme.warn ??
    resolveColor(skin.status.warn, base, resolveColor(def.status.warn, base, '#d9a441'));

  /* ---- 强调色 + hue 守卫（§2.1.3） ---- */
  let accent = resolveColor(
    skin.accent.color,
    base,
    resolveColor(def.accent.color, base, '#3b8de0'),
  );
  const accentRgb = parseColor(accent);
  if (accentRgb) {
    const warnRgb = parseColor(warn);
    if (warnRgb && hueTooClose(accentRgb, warnRgb)) {
      // 金 / 琥珀区：不动 accent，改 warn 为橙
      warn = WARN_AMBER_FALLBACK;
      warnings?.push(issue('warnAmber', { c: WARN_AMBER_FALLBACK }));
    }
    for (const [name, value] of [
      ['ok', ok],
      ['err', err],
      ['sample', sample],
    ] as const) {
      const other = parseColor(value);
      if (!other || !hueTooClose(accentRgb, other)) continue;
      const snapped = nearestAccentPoint(accentRgb, [ok, err, sample, warn]);
      warnings?.push(issue('hueGuard', { name, c: snapped }));
      accent = snapped;
      break;
    }
  }
  accent = ensureContrast(
    accent,
    contrastBg,
    resolveColor(def.accent.color, base, '#3b8de0'),
    'accent.color',
    warnings,
    fixed,
  );
  // IR2-E-06：主窗里 accent 还当图标 / 细线用——侧栏当前项图标（侧栏 + --hm-surface-active）、logo（侧栏）、
  // 卡片与卡片里的小卡上的 info 图标、段位 / MMR 折线。上面只对基底校了 3:1：普通模式「外观 · 浅色」
  // （石板预设 + 浅色基底）与「跟随系统 + 系统浅色」沿用出厂 #3b8de0，对基底 3.10，侧栏当前项只有 2.34、
  // 卡片 2.87。按这几层里最难的一层逐档调到 ≥3:1；深色出厂值与六个预校验色点在深色各层本就 ≥3.6，不动。
  if (host === 'main') {
    const sidebar = parseColor(out['--hm-base-sidebar']) ?? bgRgb;
    const thin = ACCENT_FACE_LAYERS[surfBase];
    const card = over(thin.card, bgRgb);
    accent = ensureNonTextOnFaces(accent, [
      bgRgb,
      sidebar,
      over(thin.active, sidebar),
      card,
      over(thin.card, card),
    ]);
  }
  const accentRgb2 = parseColor(accent) ?? { r: 59, g: 141, b: 224, a: 1 };

  out['--hm-accent'] = accent;
  out['--hm-accent-hover'] =
    resolveColor(skin.accent.hover, base, '') ||
    rgbToHex(adjustLightness(accentRgb2, !light, 0.08));
  out['--hm-accent-active'] = rgbToHex(adjustLightness(accentRgb2, light, 0.06));
  out['--hm-accent-soft'] = `color-mix(in srgb, ${accent} ${skin.accent.softPct}%, transparent)`;
  out['--hm-accent-line'] = `color-mix(in srgb, ${accent} ${skin.accent.linePct}%, transparent)`;
  out['--hm-accent-text'] =
    resolveColor(skin.accent.text, base, '') || textVariant(accentRgb2, contrastBg);
  // primary 按钮底：accent 对白字常常不到 4.5:1（默认 #3b8de0 只有 3.46:1），另派生一档实底；
  // hover / active 只往深走，三档白字都不低于 fill 本身（UI-08）
  const fill = fillVariant(accentRgb2);
  out['--hm-accent-fill'] = rgbToHex(fill);
  out['--hm-accent-fill-hover'] = rgbToHex(adjustLightness(fill, false, 0.04));
  out['--hm-accent-fill-active'] = rgbToHex(adjustLightness(fill, false, 0.08));

  /* ---- 状态六色 + 派生 ---- */
  const statusVars: [string, string][] = [
    ['ok', ok],
    ['warn', warn],
    ['err', err],
    ['info', resolveColor(skin.status.info, base, '') || accent],
    ['sample', sample],
    [
      'unknown',
      resolveColor(skin.status.unknown, base, resolveColor(def.status.unknown, base, '#8a93a8')),
    ],
  ];
  for (const [name, raw] of statusVars) {
    const value = ensureContrast(raw, contrastBg, raw, `status.${name}`, warnings, fixed);
    const rgb = parseColor(value) ?? { r: 128, g: 128, b: 128, a: 1 };
    out[`--hm-${name}`] = value;
    out[`--hm-${name}-soft`] = `color-mix(in srgb, ${value} 14%, transparent)`;
    out[`--hm-${name}-line`] = `color-mix(in srgb, ${value} 45%, transparent)`;
    out[`--hm-${name}-text`] =
      name === 'warn' && warn === WARN_AMBER_FALLBACK
        ? WARN_AMBER_FALLBACK_TEXT
        : textVariant(rgb, contrastBg);
    // 实底圆点（首启引导「已完成 / 出错」步骤的 .num）上压白色图标 / 数字：状态色本身只保
    // 「对底 ≥3:1」，压白字常不到 4.5（深色默认 ok 2.57 / err 4.00，色盲与高对比方案更低），
    // 与 primary 按钮同一个派生——同色相往深推到白字 ≥4.5:1（IR-E2-05-r1）
    if (name === 'ok' || name === 'err')
      out[`--hm-${name}-fill`] = rgbToHex(fillVariant({ ...rgb, a: 1 }));
  }
  out['--hm-wr-high'] = 'var(--hm-ok)';
  out['--hm-wr-mid'] = 'var(--hm-text-2)';
  out['--hm-wr-low'] = 'var(--hm-err)';

  /* ---- 舞台（§6.12 / §7.7「舞台统计条固定深底不变」）----
     三选一 / 留牌舞台格贴在游戏画面上，底是固定的 --hm-stage-bg；上面那套文字与语义色却是
     按悬浮层底色取的——浅色皮肤下取了深色版，压回深底只剩 1.1–2.5:1（D2-05）。这里按舞台
     底色另出一套 --hm-stage-*，CSS 在舞台容器里把 --hm-text* / --hm-<状态>* 重映射过去。
     舞台与悬浮层同向（深色皮肤）时原样沿用上面那套：深色下舞台一个像素都不变。 */
  Object.assign(
    out,
    stageVars(skin, textBase, out, {
      scheme,
      isDefaultScheme,
      amberWarn: warn === WARN_AMBER_FALLBACK,
    }),
  );

  /* ---- 悬浮层面 ---- */
  out['--hm-glass-blur'] = `${skin.overlay.blur}px`;
  out['--hm-glass-saturate'] = String(skin.overlay.saturate);
  out['--hm-chip-bg'] = `rgba(var(--hm-surface-rgb) / ${skin.overlay.chipAlpha})`;
  out['--hm-pop-bg'] = `rgba(var(--hm-surface-rgb) / ${skin.overlay.popAlpha})`;
  out['--hm-stage-bg'] = skin.overlay.stageBg;
  out['--hm-mask-bg'] = skin.overlay.maskBg;

  /* ---- 底图层（§7.6）---- */
  const image = host === 'main' ? skin.surface.image : skin.overlay.image;
  out['--hm-panel-image'] = image.src ? `url("${cssUrl(image.src)}")` : 'none';
  out['--hm-panel-size'] = image.fit === 'tile' ? 'auto' : image.fit;
  out['--hm-panel-position'] = image.position;
  out['--hm-panel-mask'] = String(clamp(image.mask, 0.3, 0.9));
  out['--hm-panel-blur'] = `${clamp(image.blur, 0, 20)}px`;

  /* ---- 圆角 / 动效 ---- */
  out['--hm-radius-xs'] = `${skin.shape.radiusXs}px`;
  out['--hm-radius-sm'] = `${skin.shape.radiusSm}px`;
  out['--hm-radius-md'] = `${skin.shape.radiusMd}px`;
  out['--hm-radius-lg'] = `${skin.shape.radiusLg}px`;
  out['--hm-radius-panel'] = `${skin.shape.radiusPanel}px`;
  out['--hm-motion-fast'] = skin.motion.reduce ? '0ms' : `${skin.motion.fast}ms`;
  out['--hm-motion-base'] = skin.motion.reduce ? '0ms' : `${skin.motion.base}ms`;
  out['--hm-motion-enter'] = skin.motion.reduce
    ? '0ms'
    : `${Math.round(skin.motion.base * 0.94)}ms`;

  if (fixed.n) warnings?.push(issue('contrastFixed', { n: fixed.n }));
  return out;
}

/** `url()` 里的字符串转义：只允许我们自己产出的 asset: / file: / data: 三种前缀 */
function cssUrl(src: string): string {
  return src.replace(/["\\\n\r]/g, '');
}

/** 吸附到最近的预校验强调色点，且该点不得与任何状态色过近 */
function nearestAccentPoint(accent: Rgb, avoid: string[]): string {
  const avoidRgb = avoid.map(parseColor).filter((c): c is Rgb => !!c);
  const hue = toHsl(accent).h;
  const ranked = [...ACCENT_POINTS]
    .map((hex) => ({ hex, rgb: parseColor(hex)! }))
    .sort((a, b) => hueDistance(toHsl(a.rgb).h, hue) - hueDistance(toHsl(b.rgb).h, hue));
  for (const cand of ranked) {
    if (!avoidRgb.some((c) => hueTooClose(cand.rgb, c))) return cand.hex;
  }
  return ACCENT_POINTS[0];
}

/* ═══════════════════════ 职业色 ═══════════════════════ */

/** 某职业在当前方案 / 基底下的颜色（§3.1；浅色基底只深化 wow 表） */
export function classColor(klass: string, scheme: ClassScheme, base: SkinBase): string {
  const key = (klass || 'NEUTRAL').toUpperCase();
  if (scheme === 'wow' && base === 'light' && CLASS_COLORS_LIGHT[key])
    return CLASS_COLORS_LIGHT[key];
  return CLASS_COLORS[scheme][key] ?? CLASS_COLORS[scheme].NEUTRAL;
}

/* ═══════════════════════ 局内钳制 ═══════════════════════ */

/**
 * 悬浮层 `--panel-alpha` 的实际取值（§7.7 / §7.3）。
 * CSS 里的下限永远是字面 .4（§3.9 硬约束），浅色 / 高对比 / 主播干净的更高下限由这里钳。
 */
export function clampPanelAlpha(opacity: number, preset: string, base: SkinBase): number {
  const { floor, fixed } = presetAlphaFloor(preset, base);
  if (fixed !== undefined) return fixed;
  const v = Number.isFinite(opacity) ? opacity : 0.86;
  return Math.min(1, Math.max(floor, v));
}
