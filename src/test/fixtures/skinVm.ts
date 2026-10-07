/**
 * 悬浮层「按宿主皮肤 VM 注入」用例的共用件（WASM 批 3 皮肤单源，w3-ts-overlay-skin）。
 *
 *   · 合成的 `SkinFrameVM`：每个令牌值都带标签、浅深两套与主窗那套互不相同，也不可能与按设置派生的
 *     出厂结果（slate 深色：`--hm-accent` #3b8de0、`--panel-alpha` 0.94 …）撞上——文档上出现某个值，
 *     就只可能来自 state.skin 的那一套；每套另有一个独有的探针键，换套之后旧探针必须被清掉；
 *   · 可切换的系统深浅色桩（`prefers-color-scheme`，带 change 订阅）；
 *   · 「文档上写的正是这一套」的断言：只比较字符串，不把 DOM 节点交给 node:assert。
 */
import assert from 'node:assert/strict';
import type { GlobalWindow } from 'happy-dom';
import type { SkinFrameVM, SkinVM } from '../../shared/contract/index.js';

/** 悬浮层 · 默认那套（跟随系统时 = 系统深色）：面板浅面、alpha < .7 → 全屏层打光晕 */
export const OVERLAY_DARK: SkinVM = {
  cssVars: {
    '--hm-accent': '#0a1b2c',
    '--hm-surface-rgb': '1 2 3',
    '--hm-text': '#fefdfc',
    '--hm-panel-image': 'none',
    '--hm-probe-dark': 'overlay-dark',
  },
  base: 'dark',
  tileTone: 'light',
  classScheme: 'frame',
  semanticScheme: 'tritanopia',
  panelAlpha: 0.61,
};

/** 悬浮层 · 系统浅色那套：宿主属性逐个与 OVERLAY_DARK 相反，alpha ≥ .7 → 不打光晕 */
export const OVERLAY_LIGHT: SkinVM = {
  cssVars: {
    '--hm-accent': '#2c1b0a',
    '--hm-surface-rgb': '4 5 6',
    '--hm-text': '#010203',
    '--hm-panel-image': 'none',
    '--hm-probe-light': 'overlay-light',
  },
  base: 'light',
  tileTone: 'dark',
  classScheme: 'wow',
  semanticScheme: 'deuteranopia',
  panelAlpha: 0.77,
};

/** 悬浮层 · 基底不是跟随系统时的唯一一套 */
export const OVERLAY_FIXED: SkinVM = {
  cssVars: {
    '--hm-accent': '#3c4d5e',
    '--hm-surface-rgb': '7 8 9',
    '--hm-text': '#0f0e0d',
    '--hm-panel-image': 'none',
    '--hm-probe-fixed': 'overlay-fixed',
  },
  base: 'light',
  tileTone: 'light',
  classScheme: 'frame',
  semanticScheme: 'high-contrast',
  panelAlpha: 0.9,
};

/** 主窗那套（悬浮层 / 独立面板窗里永远不该出现）：探针键与上面三套都不同 */
const mainVm = (tag: string): SkinVM => ({
  cssVars: {
    '--hm-accent': tag,
    '--hm-surface-rgb': '200 201 202',
    '--hm-text': '#123123',
    '--hm-panel-image': 'none',
    '--hm-probe-main': `main-${tag}`,
  },
  base: 'light',
  tileTone: 'light',
  classScheme: 'wow',
  semanticScheme: 'default',
});

/** 基底「跟随系统」的分片：默认两套 + autoLight 两套 */
export const AUTO_FRAME: SkinFrameVM = {
  main: mainVm('#777777'),
  overlay: OVERLAY_DARK,
  autoLight: { main: mainVm('#888888'), overlay: OVERLAY_LIGHT },
};

/** 基底固定（深 / 浅）的分片：宿主不带 autoLight */
export const FIXED_FRAME: SkinFrameVM = { main: mainVm('#999999'), overlay: OVERLAY_FIXED };

/** 全部合成套里出现过的令牌键（判「换套后旧键清掉」用） */
export const ALL_PROBE_KEYS: readonly string[] = [
  '--hm-probe-dark',
  '--hm-probe-light',
  '--hm-probe-fixed',
  '--hm-probe-main',
];

export interface SchemeStub {
  /** 改系统深浅色（不派发事件；要模拟系统切换请接着 fire()） */
  setLight(light: boolean): void;
  /** 向已订阅的 change 监听派发一次 */
  fire(): void;
  /** 当前订阅数 */
  listeners(): number;
}

/**
 * 系统深浅色桩：happy-dom 缺省按浅色回答 `prefers-color-scheme`，这里钉成可切换的值，
 * 并记下渲染层挂的 change 监听。必须在入口 import 之前装（渲染层在 main() 里订阅一次）。
 */
export function stubSystemScheme(win: GlobalWindow, light = false): SchemeStub {
  let systemLight = light;
  const cbs: (() => void)[] = [];
  Object.defineProperty(win, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      get matches(): boolean {
        return systemLight && query.includes('light');
      },
      media: query,
      addEventListener: (type: string, cb: () => void): void => {
        if (type === 'change') cbs.push(cb);
      },
      removeEventListener: (): void => undefined,
    }),
  });
  return {
    setLight(next) {
      systemLight = next;
    },
    fire() {
      for (const cb of [...cbs]) cb();
    },
    listeners: () => cbs.length,
  };
}

/** 文档上的皮肤痕迹（全是字符串，「(无)」= 属性 / 缓存不存在） */
function skinTrace(doc: GlobalWindow['document']): {
  css(name: string): string;
  attr(name: string): string;
  storage(key: string): string;
} {
  const html = doc.documentElement;
  return {
    css: (name) => html.style.getPropertyValue(name).trim(),
    attr: (name) => html.getAttribute(name) ?? '(无)',
    storage: (key) => globalThis.localStorage.getItem(key) ?? '(无)',
  };
}

/**
 * 断言文档上写的正是 `v` 这一套：令牌逐键、其余合成套的探针键已清掉、四个宿主属性、`--panel-alpha`、
 * 窗壳光晕（悬浮层按 alpha < .7、独立面板窗恒 off）、两条 localStorage 缓存（与旧路径同形）。
 */
export function assertSkinApplied(
  doc: GlobalWindow['document'],
  v: SkinVM,
  where: string,
  halo: 'on' | 'off',
): void {
  const t = skinTrace(doc);
  for (const [name, value] of Object.entries(v.cssVars)) {
    assert.equal(t.css(name), value, `${where}：令牌 ${name}`);
  }
  for (const name of ALL_PROBE_KEYS) {
    if (name in v.cssVars) continue;
    assert.equal(t.css(name), '', `${where}：别的那套的 ${name} 没清掉（或主窗那套漏进来了）`);
  }
  assert.equal(t.attr('data-base'), v.base === 'light' ? 'light' : '(无)', `${where}：data-base`);
  assert.equal(
    t.attr('data-tile-tone'),
    v.tileTone === 'light' ? 'light' : '(无)',
    `${where}：data-tile-tone`,
  );
  assert.equal(t.attr('data-class-scheme'), v.classScheme, `${where}：data-class-scheme`);
  assert.equal(t.attr('data-semantic-scheme'), v.semanticScheme, `${where}：data-semantic-scheme`);
  assert.equal(t.css('--panel-alpha'), String(v.panelAlpha), `${where}：--panel-alpha`);
  assert.equal(t.attr('data-halo'), halo, `${where}：窗壳光晕（按 VM 的 --panel-alpha 判）`);
  assert.equal(t.storage('hm.skin.vars'), JSON.stringify(v.cssVars), `${where}：令牌缓存`);
  assert.equal(
    t.storage('hm.skin.meta'),
    JSON.stringify({ base: v.base, classScheme: v.classScheme }),
    `${where}：首屏 meta 缓存`,
  );
}
