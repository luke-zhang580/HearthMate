/**
 * 皮肤注入器（FINAL-SPEC v1.1 §7.5 「主窗」/「悬浮层」两个注入点）。
 *
 * 写进文档的永远是一份 `SkinVM`（令牌表 + 宿主属性），只是来源有两个：
 *   · **宿主 VM**（WASM 批 3「皮肤单源」，悬浮层 / 独立面板窗）：宿主按皮肤设置算好 `AppState.skin`
 *     （`SkinFrameVM`，低频分片），这里只按本窗口宿主与系统深浅色挑一套（{@link applySkinVMIfChanged}）；
 *   · **设置派生**（主窗；批 3 末主窗整窗切 WASM 后随 `shared/skin.ts` 一起删）：按设置用
 *     `shared/skin.ts` 算出同形的一套（{@link applySkinFromSettings}）。两份引擎逐键一致由 Rust 生成的
 *     跨语言向量 `skinFrameVm` 锁着（contractVectors.test.ts P3-3，含令牌键序）。
 * 两条路径共用同一个写入器 {@link injectSkinVM}，它只做三件事：
 *   ① 把 token 表逐键写到 `documentElement.style`；
 *   ② 维护随皮肤联动的宿主属性（`data-base` / `data-tile-tone` / `data-class-scheme` /
 *      `data-semantic-scheme` / `--panel-alpha`）；
 *   ③ 落 localStorage 缓存，供首屏前预写上次生效的 token，避免换肤后重启闪一帧旧色（§11-15）。
 *
 * 回退开关：`skin.enabled=false`（localStorage `hm.skin.enabled`）时完全不注入，
 * 界面退回 tokens.css 的静态默认值（§9.5）。
 */
import {
  clampPanelAlpha,
  deriveSimple,
  resolvedSurfaceTone,
  skinToCssVars,
  tileSurfaceTone,
  validateSkin,
  type SkinHost,
  type SkinIssue,
  type SkinJson,
  type SkinSettings,
} from '../../shared/skin.js';
import type { SkinFrameVM, SkinVM } from '../../shared/contract/index.js';
import { hostBgImageCss } from './shared/bridge.js';

/**
 * 系统深浅色偏好。Tauri 的 webview（WebView2 / WebKitGTK）会把宿主 OS 的主题透给
 * `prefers-color-scheme`，所以 matchMedia 够用，不必再开一条主题 IPC。取不到（测试环境无 matchMedia）时按深色算。
 */
export function prefersLightScheme(): boolean {
  try {
    return window.matchMedia?.('(prefers-color-scheme: light)').matches === true;
  } catch {
    return false;
  }
}

/** 已注册的系统主题监听：同一窗口只挂一次 */
let schemeListenerBound = false;

/**
 * 系统深浅色切换时回调。`skinBase === 'auto'` 的窗口靠它跟随——
 * 媒体查询本身只能改 CSS，而本仓库的颜色全走 JS 注入的 token，必须重算一遍
 * （主窗按设置重算；悬浮层改挑宿主 VM 的另一套，见 applySkinVMIfChanged）。
 */
export function onSystemSchemeChange(cb: () => void): void {
  if (schemeListenerBound) return;
  let mql: MediaQueryList | undefined;
  try {
    mql = window.matchMedia?.('(prefers-color-scheme: light)');
  } catch {
    return;
  }
  if (!mql?.addEventListener) return;
  schemeListenerBound = true;
  mql.addEventListener('change', () => cb());
}

const CACHE_KEY = 'hm.skin.vars';
const CACHE_META_KEY = 'hm.skin.meta';
const ENABLED_KEY = 'hm.skin.enabled';

/** 上一次注入的键集合：换皮肤时要把这次没写的键删掉，否则旧值会残留 */
let lastKeys: string[] = [];

function readLocal(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/**
 * 本窗口最近一次写进（或读到）localStorage 的值。localStorage 是同步 IO：悬浮层每帧都会
 * 走到皮肤注入，内容没变还照写两次，就是每帧两次同步磁盘写（UI-05）。
 */
const localMemo = new Map<string, string>();

/** 内容变化才写；返回是否真的发生了写入 */
function writeLocal(key: string, value: string): boolean {
  const known = localMemo.has(key) ? localMemo.get(key) : readLocal(key);
  if (known === value) {
    localMemo.set(key, value);
    return false;
  }
  try {
    localStorage.setItem(key, value);
    localMemo.set(key, value);
    return true;
  } catch {
    /* 隐私模式 / 配额满：缓存只是防闪色的优化，失败不影响功能 */
    return false;
  }
}

/** §9.5 回退开关 */
function skinEnabled(): boolean {
  return readLocal(ENABLED_KEY) !== 'false';
}

/** 逐键写 `--hm-*`，并清掉上一批里这次不再出现的键 */
function applySkin(vars: Record<string, string>): void {
  const root = document.documentElement;
  for (const key of lastKeys) if (!(key in vars)) root.style.removeProperty(key);
  for (const [key, value] of Object.entries(vars)) root.style.setProperty(key, value);
  lastKeys = Object.keys(vars);
}

export interface SkinApplyInput extends SkinSettings {
  /** 悬浮层不透明度（主窗也要读：外观组的滑杆与 `.skin-preview` 同源） */
  overlayOpacity: number;
}

interface SkinApplyResult {
  skin: SkinJson;
  vars: Record<string, string>;
  /** 高级层校验 / hue 守卫 / 对比度兜底产生的回退原因行（§7.8） */
  warnings: SkinIssue[];
  errors: SkinIssue[];
}

/**
 * 单张底图地址 → 可直接写进 `background-image` 的值（设置页缩略图用）。
 *
 * 与 `--hm-panel-image` 同一条宿主改写：Tauri 下 `file://` 换成资产协议地址（EN-17 删掉
 * CSP 的 `file:` 之后，直接写 `url("file://…")` 必然被拦）；`data:` / `asset:` 原样。
 */
export function skinImageCss(src: string): string {
  return src ? hostBgImageCss(`url("${src}")`) : '';
}

/**
 * 简单层 + 高级层 → 生效皮肤。
 * 顺序即 §7.8 的三层回退：预设打底 → 简单层 → 高级层（`validateSkin.ok` 才采纳）。
 */
function resolveSkin(s: SkinApplyInput): SkinApplyResult {
  const simple = deriveSimple(s, prefersLightScheme());
  const advanced = validateSkin(s.skinAdvancedJson || '{}', simple);
  const skin = advanced.ok ? advanced.skin : simple;
  const warnings = [...advanced.warnings];
  // 宿主注入点之二（其一是 shared/cardArt 的协议前缀）：底图 URL 在 Tauri 下要走
  // convertFileSrc，无宿主（单测）时原样返回。宿主 VM 路径过同一个 withHostImage。
  const vars = withHostImage(skinToCssVars(skin, currentHost(), { warnings }));
  return { skin, vars, warnings, errors: advanced.errors };
}

/** 本文档是哪个宿主：`overlay.html` 写了 `data-host="overlay"`，独立面板窗另加 `body.solo-panel` */
function currentHost(): SkinHost {
  if (document.documentElement.dataset.host !== 'overlay') return 'main';
  return document.body.classList.contains('solo-panel') ? 'solo' : 'overlay';
}

/**
 * 皮肤指纹的设置键：只有它们变了才需要重算 token 表并写 documentElement。
 * 与 shared/skin.SkinSettings 同表（12 键）+ overlayOpacity（`.skin-preview` 与 alpha 钳制要用），
 * 也与宿主 `hm-app::skin_vm::SKIN_FP_KEYS`（皮肤分片的重发条件）同表。
 * 主窗用它；悬浮层改读宿主 VM 后只在回落路径（宿主没给 `skin` 分片）上用（UI-05：悬浮层此前每帧整套重算）。
 */
export const SKIN_FP_KEYS = [
  'skinPreset',
  'skinBase',
  'skinBgMode',
  'skinBgColor',
  'skinBgImage',
  'skinBgMask',
  'skinBgBlur',
  'skinBgFit',
  'skinAccent',
  'skinClassScheme',
  'skinSemanticScheme',
  'skinAdvancedJson',
  'overlayOpacity',
] as const satisfies readonly (keyof SkinApplyInput)[];

/**
 * 皮肤输入指纹。系统深浅色进指纹：skinBase === 'auto' 时它就是实际生效的基底，设置键
 * 一个都没变也必须重算（媒体查询只管 CSS，本仓库的颜色全是 JS 注入的）；宿主进指纹：
 * 同一套设置在主窗 / 悬浮层 / 独立面板窗产出的表面 RGB 与 alpha 钳制不同。
 */
export function skinFingerprint(s: SkinApplyInput): string {
  return [...SKIN_FP_KEYS.map((k) => String(s[k])), prefersLightScheme(), currentHost()].join('|');
}

/** 最近一次真正注入时的指纹（任何调用方注入都会更新它，含设置页的拖动 / 取色预览） */
let lastSkinFp = '';

/**
 * render 循环上次看到的**设置**指纹（IR-E-18）。
 * 此前循环与预览共用 lastSkinFp：设置页拖取色器时预览改写了它，下一帧 state 推送
 * （对局中每秒好几帧）时循环拿旧设置一比「变了」，把旧皮肤整套写回，预览在新旧之间闪。
 * 现在循环只在**设置本身**变了时才注入；设置变成的恰好是当前已注入的样子（预览后落盘）就不再重写。
 */
let lastLoopFp = '';

/**
 * 指纹守卫版的注入：设置指纹与上一帧相同就什么都不做，返回 null。
 * 主窗 render 循环走这里；悬浮层只在宿主没给 `skin` 分片时（老宿主 / DOM 夹具）回落到这里，
 * 正常走 applySkinVMIfChanged。
 */
export function applySkinIfChanged(s: SkinApplyInput): SkinApplyResult | null {
  const fp = skinFingerprint(s);
  if (fp === lastLoopFp) return null;
  lastLoopFp = fp;
  if (fp === lastSkinFp) return null;
  return applySkinFromSettings(s);
}

/**
 * 应用皮肤（无守卫，总是重算）。设置页外观组要拿回退原因时直接调；render 循环走
 * applySkinIfChanged。
 * @returns 回退原因，供设置页外观组渲染 `.note.warn`
 */
export function applySkinFromSettings(s: SkinApplyInput): SkinApplyResult {
  // 先记指纹再算：解析抛错时同一份坏输入不会每帧重试、每帧刷 console
  lastSkinFp = skinFingerprint(s);
  // 宿主 VM 路径的守卫作废：本次按设置写了文档，之后若又收到 VM，首帧必须重新注入
  forgetSkinVM();
  const result = resolveSkin(s);
  if (!skinEnabled()) return result;
  injectSkinVM(settingsSkinVM(result, s, currentHost()));
  return result;
}

/**
 * 设置派生的那套 VM：与宿主 `hm_contract::skin::skin_frame_vm` 的 `host_vm` 同口径，
 * 也就是 contractVectors.test.ts P3-3 的 `tsSkinVm`（那里逐键对拍 Rust 产出）。
 * 唯一的差别是令牌表已经过底图协议改写（resolveSkin 里做的，见 withHostImage）。
 */
function settingsSkinVM(result: SkinApplyResult, s: SkinApplyInput, host: SkinHost): SkinVM {
  const tileTone = tileSurfaceTone(result.skin, host);
  const vm: SkinVM = {
    cssVars: result.vars,
    base: resolvedSurfaceTone(result.skin),
    tileTone,
    classScheme: result.skin.semantic.classScheme,
    semanticScheme: result.skin.semantic.semanticScheme,
  };
  // 悬浮层 alpha 钳制：CSS 下限永远是字面 .4，浅色 / 高对比 / 主播干净的更高下限在这里生效。
  // 「浅色 ≥.55」护的是浅面板压游戏画面时的深字，按面板面明暗判（IR2-F-01，与 data-tile-tone 同源）：
  // 象牙 + 深色基底的面板仍是浅面，此前按名义基底只钳到 .4；石板 + 浅色基底的面板是深面，照深色 .4
  if (host !== 'main') vm.panelAlpha = clampPanelAlpha(s.overlayOpacity, s.skinPreset, tileTone);
  return vm;
}

/**
 * 令牌表 → 本窗口可直接注入的表：`--hm-panel-image` 走宿主改写（shared/bridge.hostBgImageCss：
 * `file://` 换资产协议地址、内置纹理 `asset:<名>` 换页面同源绝对地址；`data:` 与已经改写过的地址原样），
 * 其余原样。不改入参——宿主 VM 是分片缓存里的同一个对象，下一帧还要拿它比身份。
 *
 * 为什么宿主 VM 不直接给改写后的地址：资产协议的根 URL 按平台不同（Windows `http://asset.localhost/`、
 * 其余 `asset://localhost/`），`asset:<名>` 要按本页 `document.baseURI` 解析，两者都只有 webview 知道。
 */
function withHostImage(vars: Record<string, string>): Record<string, string> {
  const image = vars['--hm-panel-image'];
  if (!image) return vars;
  const css = hostBgImageCss(image);
  // 展开再覆盖同名键：键保持原位置，令牌写入序不变
  return css === image ? vars : { ...vars, '--hm-panel-image': css };
}

/**
 * 写入器：把一套「本窗口可直接注入」的 VM 写进 documentElement。宿主 VM 路径与设置派生路径
 * 共用它——两条路径写什么、按什么顺序写完全相同，差别只在 VM 从哪来。
 */
function injectSkinVM(vm: SkinVM): void {
  const root = document.documentElement;
  // 浅 / 深：tokens.css 的 B 段挂在 html[data-base="light"] 上。按**真实底色**的明暗取
  // （IR-E2-06），不是名义 skin.base——高级层 JSON 可能写「浅基底 + 深底色」，那种组合下
  // data-base 若仍按名义定成 light，B 段的薄叠加层（--hm-surface-1/-track/-tie 等，
  // 不进 skinToCssVars 的内联输出）会跟内联写的深色文字 / 强调色对不上，卡片 / 输入框 /
  // 进度条这些只靠薄叠加层撑的面几乎「消失」。
  if (vm.base === 'light') root.dataset.base = 'light';
  else delete root.dataset.base;
  // 卡图行的浅面配方（卡名底片 / 行态底片 / 未知宝石白字）另按**卡图行所在面板面**的明暗挂
  // （IR-H2-02-r2）：悬浮层 / 独立面板窗的面板面是 overlay.surfaceRgb，可以与主窗底色不同档——
  // 「象牙」+ 深色基底时主窗深底、面板浅面，只看 data-base 会让白字卡名压浅底（1.22:1）。
  // 悬浮层宿主里，不进内联表的面板令牌（--hm-mark / 薄叠加层 / 光晕 / color-scheme）也按它切
  // （IR2-F-01，tokens.css `html[data-host='overlay'][data-tile-tone]` 两块）：石板 + 浅色基底时
  // data-base=light 而面板仍深，只看 data-base 会让深色标记压深面板（1.5–1.8:1）。
  // 首屏预写（primeSkinFromCache）不预挂它：缓存是各宿主共用的一份，面板面明暗按宿主而异，
  // 首帧 render 注入即更正（悬浮层本来就不调首屏预写）。
  if (vm.tileTone === 'light') root.dataset.tileTone = 'light';
  else delete root.dataset.tileTone;
  root.dataset.classScheme = vm.classScheme;
  root.dataset.semanticScheme = vm.semanticScheme;
  // color-scheme 不必再用 JS 内联覆盖（IR-E2-08）：`html[data-base='light']` /
  // `html[data-base='light'] body` 的选择器特异性天然高于裸 `html`/`body`
  // （main.css 的 color-scheme: dark 就是这么写的），data-base 一改，CSS 自己就切对了。

  applySkin(vm.cssVars);

  // 悬浮层 / 独立面板窗才有（§7.7 预设钳制后的值）；主窗的 VM 不带
  if (vm.panelAlpha !== undefined) root.style.setProperty('--panel-alpha', String(vm.panelAlpha));

  const image = vm.cssVars['--hm-panel-image'] ?? 'none';
  toggleBgImage(image !== 'none');
  if (image !== 'none') probeBgImage(image);

  writeLocal(CACHE_KEY, JSON.stringify(vm.cssVars));
  writeLocal(
    CACHE_META_KEY,
    // IR-E2-06：缓存的也是真实底色（不是名义 skin.base），首屏预写（primeSkinFromCache）
    // 才会给 data-base 挂对值，与本次刚写的内联 token 同一档
    JSON.stringify({ base: vm.base, classScheme: vm.classScheme }),
  );
}

/* ───────────── 宿主 VM 路径（WASM 批 3「皮肤单源」：悬浮层 / 独立面板窗） ───────────── */

/**
 * 守卫快路径：上次处理过的分片对象 + 系统深浅色 + 宿主。分片只在皮肤输入变化时由宿主重发，
 * 其余帧渲染层合回的是缓存里的同一个对象（tauri/api.ts withI18n），对象没换就不必看内容。
 */
let lastVmFrame: SkinFrameVM | null = null;
let lastVmLight = false;
let lastVmHost: SkinHost | null = null;
/**
 * 守卫慢路径：上次真正注入的那套 VM 的内容。get-state / renderer-ready 整份补发时分片换了对象、
 * 内容没变；基底不是「跟随系统」时系统换深浅色挑出来的也还是同一套——这两种都不重写。
 */
let lastVmKey = '';

function forgetSkinVM(): void {
  lastVmFrame = null;
  lastVmHost = null;
  lastVmKey = '';
}

/** 上一个被形状闸拒掉的分片：同一个对象只告警一次（回落之后每帧都会再判一次，日志不能每帧刷） */
let lastRejectedFrame: unknown;

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

const SKIN_TONES: readonly unknown[] = ['dark', 'light'];

/**
 * 一套 `SkinVM` 的形状：令牌表是「键 → 字符串」的对象，两个明暗档是 dark / light，两个方案是字符串，
 * `panelAlpha` 是有限数。`needAlpha`：悬浮层那套必须带 `panelAlpha`（宿主 host_vm 只给非主窗、且总给），
 * 缺了 `--panel-alpha` 就停在上一套或缺省、光晕判定跟着错。
 */
function isSkinVM(v: unknown, needAlpha: boolean): boolean {
  if (!isPlainObject(v)) return false;
  const vars = v.cssVars;
  if (!isPlainObject(vars)) return false;
  for (const value of Object.values(vars)) if (typeof value !== 'string') return false;
  const alpha = v.panelAlpha;
  const alphaOk =
    alpha === undefined ? !needAlpha : typeof alpha === 'number' && Number.isFinite(alpha);
  return (
    alphaOk &&
    SKIN_TONES.includes(v.base) &&
    SKIN_TONES.includes(v.tileTone) &&
    typeof v.classScheme === 'string' &&
    typeof v.semanticScheme === 'string'
  );
}

/**
 * 宿主皮肤分片的形状闸（NEW-r12-ts-overlay-skin-01）：`main` / `overlay` 两套齐全且各自成形，`autoLight`
 * 缺省或同样两套齐全。只在分片对象 / 系统深浅色 / 宿主换了时判（守卫快路径之后），热帧不付这笔账。
 * 宿主恒给 serde 结构完整的 SkinFrameVM 或 null（`skin_vm.rs` 序列化失败回 null），所以出货里走不到
 * 「不成形」——只防契约漂移。
 */
function isSkinFrameVM(frame: unknown): frame is SkinFrameVM {
  const hostsOk = (h: unknown): boolean =>
    isPlainObject(h) && isSkinVM(h.main, false) && isSkinVM(h.overlay, true);
  if (!isPlainObject(frame) || !hostsOk(frame)) return false;
  // 宿主在基底不是「跟随系统」时整键不发（serde skip）；null 与缺省同义（pickSkinVM 也这么挑）
  return frame.autoLight === undefined || frame.autoLight === null || hostsOk(frame.autoLight);
}

/**
 * 从宿主皮肤分片里挑本窗口那一套：基底「跟随系统」（宿主才给 `autoLight`）且系统偏好浅色时取浅色两套，
 * 否则取默认两套（auto 时即系统深色那两套）；主窗取 `main`，悬浮层与独立面板窗取 `overlay`
 * （shared/skin 里 `solo` 与 `overlay` 只在 `host === 'main'` 的判定上有别，两者同表）。
 */
function pickSkinVM(frame: SkinFrameVM, prefersLight: boolean, host: SkinHost): SkinVM {
  const hosts = prefersLight && frame.autoLight ? frame.autoLight : frame;
  return host === 'main' ? hosts.main : hosts.overlay;
}

/**
 * 按宿主下发的皮肤 VM 注入（悬浮层每帧的窗壳刷新走这里）。返回：
 *   · 那一套（未经底图改写的原样）——写进了文档；
 *   · `null`——本窗口该用的那一套内容没变，什么都没做；
 *   · `false`——分片不是完整的 SkinFrameVM（形状闸 {@link isSkinFrameVM}）。什么都没写，**也不记进守卫**：
 *     调用方照「分片缺席」回落按设置派生（overlay.ts applyFrameChrome）；下一帧同一个对象再到时重新判一次，
 *     仍不对就仍回落（回落路径自己的设置指纹守卫保证不重复写文档），设置变了照样跟着重新派生。
 * 系统深浅色变化由调用方订阅（onSystemSchemeChange → 重渲染），这里每次按当时的系统偏好挑。
 */
export function applySkinVMIfChanged(frame: unknown): SkinVM | null | false {
  const light = prefersLightScheme();
  const host = currentHost();
  if (frame === lastVmFrame && light === lastVmLight && host === lastVmHost) return null;
  // 形状闸在记守卫之前（NEW-r12-ts-overlay-skin-01）：此前先记下分片对象再挑那一套，形状不对时
  // `undefined.cssVars` 抛错，overlay.ts 的 catch 只补 --panel-alpha；下一帧同一个对象走快路径返回 null，
  // 整窗停在 tokens.css 缺省值或上一套，既不回落设置派生、也不再重试
  if (!isSkinFrameVM(frame)) {
    if (frame !== lastRejectedFrame) {
      lastRejectedFrame = frame;
      console.warn('[skin] 宿主皮肤分片不是完整的 SkinFrameVM，按设置派生');
    }
    return false;
  }
  lastVmFrame = frame;
  lastVmLight = light;
  lastVmHost = host;
  const vm = pickSkinVM(frame, light, host);
  const key = JSON.stringify(vm);
  if (key === lastVmKey) return null;
  // 先记内容再写：写入抛错时同一份 VM 不会每帧重试（与 applySkinFromSettings 先记指纹同理）
  lastVmKey = key;
  // 设置派生路径的守卫作废：之后若又回落那条路（宿主没给 skin），首帧必须重新注入
  lastSkinFp = '';
  lastLoopFp = '';
  if (!skinEnabled()) return vm;
  injectSkinVM({ ...vm, cssVars: withHostImage(vm.cssVars) });
  return vm;
}

/** 底图层的开关类（主窗 `body::before/::after`、悬浮层 `.panel::before/::after` 都由它驱动） */
function toggleBgImage(on: boolean): void {
  document.body?.classList.toggle('has-bg-image', on);
}

let probedUrl = '';
let onImageFailed: ((url: string) => void) | undefined;

/** 注册底图加载失败回调（§7.6：回退纯色 + toast warn「背景图加载失败，已改用纯色」） */
export function onSkinImageFailed(cb: (url: string) => void): void {
  onImageFailed = cb;
}

/** `url("…")` → 裸 URL */
function unwrapUrl(value: string): string {
  const m = /^url\(["']?(.*?)["']?\)$/.exec(value.trim());
  return m ? m[1]! : '';
}

/** 探测底图是否真的能加载；失败就摘掉底图层并通知调用方（§7.6 / §7.8） */
function probeBgImage(cssValue: string): void {
  const url = unwrapUrl(cssValue);
  if (!url || url === probedUrl) return;
  probedUrl = url;
  const img = new Image();
  img.onerror = (): void => {
    if (probedUrl !== url) return;
    toggleBgImage(false);
    document.documentElement.style.setProperty('--hm-panel-image', 'none');
    onImageFailed?.(url);
  };
  img.src = url;
}

/**
 * 首屏预写（§5.1 / §11-15）：在 render 跑起来之前用上次生效的 token 铺一遍，
 * 避免「先闪默认深灰再变成用户皮肤」。缓存损坏时静默跳过。
 */
export function primeSkinFromCache(): void {
  if (!skinEnabled()) return;
  const raw = readLocal(CACHE_KEY);
  if (!raw) return;
  try {
    const vars = JSON.parse(raw) as unknown;
    if (!vars || typeof vars !== 'object' || Array.isArray(vars)) return;
    const clean: Record<string, string> = {};
    for (const [k, v] of Object.entries(vars as Record<string, unknown>)) {
      // 只认我们自己写的键名，防被篡改的 localStorage 注入任意 CSS 属性
      if (/^--hm-[a-z0-9-]+$/.test(k) && typeof v === 'string' && v.length <= 200) clean[k] = v;
    }
    applySkin(clean);
    const meta = JSON.parse(readLocal(CACHE_META_KEY) ?? '{}') as {
      base?: string;
      classScheme?: string;
    };
    if (meta.base === 'light') {
      document.documentElement.dataset.base = 'light';
      document.documentElement.style.colorScheme = 'light';
    }
    if (meta.classScheme === 'frame') document.documentElement.dataset.classScheme = 'frame';
  } catch {
    /* 缓存损坏：正常走 render 的注入 */
  }
}

/** 设置页「全部重置外观」用：把注入痕迹清干净，回到 tokens.css 静态默认 */
export function clearSkin(): void {
  lastSkinFp = '';
  lastLoopFp = '';
  forgetSkinVM();
  const root = document.documentElement;
  for (const key of lastKeys) root.style.removeProperty(key);
  lastKeys = [];
  delete root.dataset.base;
  delete root.dataset.tileTone;
  delete root.dataset.classScheme;
  delete root.dataset.semanticScheme;
  root.style.colorScheme = '';
  if (document.body) document.body.style.colorScheme = '';
  toggleBgImage(false);
  writeLocal(CACHE_KEY, '');
}
