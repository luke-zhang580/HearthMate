/**
 * r13 w3-overlay-skin-lock（NEW-r12-ts-overlay-skin-01 / LOG-r12 §6.2 ⑧）：宿主皮肤分片**非 null 但形状不对**时，
 * 出货的 TS 悬浮层回落按设置派生（与分片缺席同一条路），且不把这个坏对象记成「已应用」。
 *
 * 修前：`applySkinVMIfChanged` 先记下分片对象再挑那一套，`skin: {}` / 缺 `overlay` 时 `undefined.cssVars` 抛错，
 * overlay.ts 的 catch 只补 `--panel-alpha`；下一帧同一个对象走快路径返回 null——整窗停在 tokens.css 缺省值或
 * 上一套，既不回落、也不再重试（设置改了也不跟）。宿主恒给完整结构或 null，这条路出货里走不到，只防契约漂移。
 *
 * 起真入口（createOverlay + 假桥），按序推帧：
 *   ① 首帧就是 `skin: {}`（get-state 快照）→ 按设置派生，没有 `[overlay] applySkin failed`；
 *   ② 同一个 `{}` 对象、改了强调色 → 跟着重新派生（坏对象没被记成已应用）；
 *   ③ 同一个 `{}` 对象、设置不变连推几帧 → 一个令牌、一条缓存都不写（回落路径的设置指纹守卫），告警也只打一次；
 *   ④ 完整分片到 → 照 VM 注入；
 *   ⑤ 缺 `overlay` → 回落；之后同一个完整分片对象再到，必须重新注入（守卫已被回落作废）；
 *   ⑥ `overlay` 字段类型错（令牌表不是对象 / 令牌值不是字符串 / 明暗档不认识 / alpha 不是数或缺失 / 方案不是字符串）
 *      与 `autoLight` 不成形、`skin: null` → 每一种都回落，每次之间完整分片都能重新注入。
 * 期望值用 TS 引擎按同一份设置现算（与回落路径同口径），比令牌缓存原文（不经 CSS 序列化）。
 *
 * 一个文件只起一次入口：悬浮层子模块是模块级单例。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { GlobalWindow } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, sleep } from './fixtures/entry';
import {
  ALL_PROBE_KEYS,
  AUTO_FRAME,
  OVERLAY_DARK,
  assertSkinApplied,
  stubSystemScheme,
} from './fixtures/skinVm';
import {
  clampPanelAlpha,
  deriveSimple,
  resolvedSurfaceTone,
  skinToCssVars,
  tileSurfaceTone,
  validateSkin,
} from '../shared/skin.js';
import type { AppSettings, AppState, SkinFrameVM, SkinVM } from '../shared/contract/index.js';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

/** 回落路径按这份设置在悬浮层（系统深色）派生出的那一套：resolveSkin + settingsSkinVM 同口径 */
function settingsVm(s: AppSettings): SkinVM {
  const simple = deriveSimple(s, false);
  const advanced = validateSkin(s.skinAdvancedJson || '{}', simple);
  const skin = advanced.ok ? advanced.skin : simple;
  const tileTone = tileSurfaceTone(skin, 'overlay');
  return {
    cssVars: skinToCssVars(skin, 'overlay'),
    base: resolvedSurfaceTone(skin),
    tileTone,
    classScheme: skin.semantic.classScheme,
    semanticScheme: skin.semantic.semanticScheme,
    panelAlpha: clampPanelAlpha(s.overlayOpacity, s.skinPreset, tileTone),
  };
}

/** 文档上的皮肤痕迹是按设置 `s` 派生的那一套（不是任何合成分片），合成套的探针键全部清掉 */
function assertFallback(doc: GlobalWindow['document'], s: AppSettings, where: string): void {
  const want = settingsVm(s);
  const html = doc.documentElement;
  const css = (name: string): string => html.style.getPropertyValue(name).trim();
  assert.equal(css('--hm-accent'), want.cssVars['--hm-accent'], `${where}：没回落按设置派生`);
  for (const name of ALL_PROBE_KEYS)
    assert.equal(css(name), '', `${where}：合成套的 ${name} 没清掉`);
  assert.equal(
    html.getAttribute('data-base') ?? '(无)',
    want.base === 'light' ? 'light' : '(无)',
    `${where}：data-base`,
  );
  assert.equal(
    html.getAttribute('data-tile-tone') ?? '(无)',
    want.tileTone === 'light' ? 'light' : '(无)',
    `${where}：data-tile-tone`,
  );
  assert.equal(
    html.getAttribute('data-class-scheme'),
    want.classScheme,
    `${where}：data-class-scheme`,
  );
  assert.equal(
    html.getAttribute('data-semantic-scheme'),
    want.semanticScheme,
    `${where}：data-semantic-scheme`,
  );
  assert.equal(css('--panel-alpha'), String(want.panelAlpha), `${where}：--panel-alpha`);
  assert.equal(
    html.getAttribute('data-halo'),
    want.panelAlpha! < 0.7 ? 'on' : 'off',
    `${where}：窗壳光晕`,
  );
  assert.equal(
    globalThis.localStorage.getItem('hm.skin.vars'),
    JSON.stringify(want.cssVars),
    `${where}：令牌缓存不是按设置派生的那一份`,
  );
  assert.equal(
    globalThis.localStorage.getItem('hm.skin.meta'),
    JSON.stringify({ base: want.base, classScheme: want.classScheme }),
    `${where}：首屏 meta 缓存`,
  );
}

/** 形状不对的分片（运行期才可能出现，类型上一律按「宿主发来的未知值」处理） */
const bad = (v: unknown): SkinFrameVM => v as SkinFrameVM;

test('皮肤分片非 null 但形状不对（{} / 缺 overlay / overlay 字段类型错）：回落按设置派生，且同一个对象下一帧照样重判', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    document.documentElement.dataset.host = 'overlay';
    stubSystemScheme(window, false);

    const tokenWrites: string[] = [];
    const storageWrites: string[] = [];
    const proto = Object.getPrototypeOf(globalThis.localStorage) as {
      setItem(this: Storage, k: string, v: string): void;
    };
    const origSet = proto.setItem;
    proto.setItem = function (this: Storage, k: string, v: string): void {
      storageWrites.push(k);
      origSet.call(this, k, v);
    };
    const style = document.documentElement.style as unknown as {
      setProperty(k: string, v: string): void;
    };
    const origProp = style.setProperty.bind(style);
    style.setProperty = (k: string, v: string): void => {
      if (k.startsWith('--hm-') || k === '--panel-alpha') tokenWrites.push(k);
      origProp(k, v);
    };
    const errors: string[] = [];
    const warns: string[] = [];
    const origError = console.error;
    const origWarn = console.warn;
    console.error = (...args: unknown[]): void => {
      errors.push(args.map((a) => (a instanceof Error ? a.message : String(a))).join(' '));
    };
    console.warn = (...args: unknown[]): void => {
      warns.push(args.map(String).join(' '));
    };
    const skinWarns = (): number => warns.filter((w) => w.includes('[skin]')).length;

    try {
      const EMPTY = bad({});
      const bridge = fakeBridge<object>(baseState({ skin: EMPTY }));
      const mod = await importRenderer<OverlayModule>('overlay.js');
      const ov = mod.createOverlay(bridge.api);
      await ov.start();
      const show = (skin: SkinFrameVM | null, settings: Partial<AppSettings> = {}): void => {
        const next: AppState = {
          ...bridge.state,
          settings: { ...bridge.state.settings, ...settings },
          skin: skin as SkinFrameVM,
        };
        bridge.push(next);
        ov.render();
      };
      const settings = (): AppSettings => bridge.state.settings;

      // ① 首帧：get-state 快照里就是 {}
      assert.ok(tokenWrites.includes('--hm-accent'), '首帧没经 setProperty 写令牌，计数不作数');
      assertFallback(document, settings(), '① 首帧 skin: {}');
      assert.equal(skinWarns(), 1, '形状闸没告警（或告警了不止一次）');

      // ② 同一个 {} 对象、改了强调色：坏对象没被记成「已应用」，回落路径跟着重新派生
      const before = globalThis.localStorage.getItem('hm.skin.vars');
      show(EMPTY, { skinAccent: '#1e9e5a' });
      assertFallback(document, settings(), '② 同一个 {}、改强调色');
      assert.notEqual(
        globalThis.localStorage.getItem('hm.skin.vars'),
        before,
        '② 改了强调色令牌缓存却没变：回落没跟设置走（坏对象被当成已应用？）',
      );

      // ③ 同一个 {} 对象、设置不变连推：回落路径的设置指纹守卫兜住，不重写；同一个对象只告警一次
      tokenWrites.length = 0;
      storageWrites.length = 0;
      for (let i = 0; i < 4; i += 1) show(EMPTY);
      assert.deepEqual([...tokenWrites], [], '③ 皮肤输入没变却重写了令牌');
      assert.deepEqual([...storageWrites], [], '③ 皮肤输入没变却写了 localStorage');
      assert.equal(skinWarns(), 1, '③ 同一个坏对象每帧都在告警');
      assertFallback(document, settings(), '③ 守卫之后');

      // ④ 完整分片到：照 VM 注入
      show(AUTO_FRAME);
      assertSkinApplied(document, OVERLAY_DARK, '④ 完整分片', 'on');

      // ⑤ 缺 overlay → 回落；之后同一个完整分片对象再到，必须重新注入
      show(bad({ main: AUTO_FRAME.main, autoLight: AUTO_FRAME.autoLight }));
      assertFallback(document, settings(), '⑤ 缺 overlay');
      show(AUTO_FRAME);
      assertSkinApplied(document, OVERLAY_DARK, '⑤ 回落之后完整分片再到', 'on');

      // ⑥ overlay 字段类型错 / autoLight 不成形 / null：每一种都回落，之间完整分片都能重新注入
      const noAlpha: Record<string, unknown> = { ...OVERLAY_DARK };
      delete noAlpha.panelAlpha;
      const variants: [string, unknown][] = [
        ['overlay.cssVars 是字符串', { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, cssVars: 'x' } }],
        ['overlay.cssVars 是数组', { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, cssVars: [] } }],
        [
          'overlay.cssVars 里有非字符串值',
          {
            ...AUTO_FRAME,
            overlay: { ...OVERLAY_DARK, cssVars: { ...OVERLAY_DARK.cssVars, '--hm-accent': 5 } },
          },
        ],
        ['overlay.base 是数字', { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, base: 1 } }],
        [
          'overlay.tileTone 不认识',
          { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, tileTone: 'dim' } },
        ],
        [
          'overlay.panelAlpha 是字符串',
          { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, panelAlpha: '0.61' } },
        ],
        ['overlay 缺 panelAlpha', { ...AUTO_FRAME, overlay: noAlpha }],
        [
          'overlay.classScheme 是 null',
          { ...AUTO_FRAME, overlay: { ...OVERLAY_DARK, classScheme: null } },
        ],
        ['overlay 是字符串', { ...AUTO_FRAME, overlay: 'overlay' }],
        [
          'autoLight 缺 overlay（系统深色时用不到它，整份照样不收）',
          { ...AUTO_FRAME, autoLight: { main: AUTO_FRAME.main } },
        ],
        ['分片是数组', [AUTO_FRAME]],
        ['分片是 null', null],
      ];
      for (const [label, frame] of variants) {
        show(bad(frame));
        assertFallback(document, settings(), `⑥ ${label}`);
        show(AUTO_FRAME);
        assertSkinApplied(document, OVERLAY_DARK, `⑥ ${label} 之后完整分片再到`, 'on');
      }

      assert.deepEqual(
        errors.filter((e) => e.includes('applySkin')),
        [],
        `形状不对的分片不该再走 catch：\n${errors.join('\n')}`,
      );
      await sleep(30);
    } finally {
      proto.setItem = origSet;
      style.setProperty = origProp;
      console.error = origError;
      console.warn = origWarn;
    }
  });
});
