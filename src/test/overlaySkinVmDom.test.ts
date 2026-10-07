/**
 * WASM 批 3「皮肤单源」（w3-ts-overlay-skin）：出货的 TS 悬浮层按宿主下发的皮肤 VM 注入。
 *
 * 宿主（hm-app::skin_vm）按皮肤设置算好 `AppState.skin`（SkinFrameVM，低频分片）；悬浮层只按本窗口挑
 * `overlay` 那套、基底跟随系统且系统浅色时挑 `autoLight.overlay`，写令牌与宿主属性。这里起真入口
 * （createOverlay + 假桥），喂合成的 VM（fixtures/skinVm.ts：每个值都与按设置派生的出厂结果不同），于是
 * 文档上出现的每个值都只可能来自 state.skin 的那一套：
 *   ① 首帧按 state.skin.overlay 注入——不是 main 那套，也不是按 settings 自己派生；
 *   ② 分片对象不变 / 换了对象但内容相同（get-state 整份补发）/ 只改了皮肤设置而分片没变：一个令牌、
 *      一条缓存都不写；
 *   ③ 系统换到浅色（不推新帧，靠悬浮层自己订阅的 change）：改挑 autoLight.overlay，上一套独有的令牌清掉；
 *      换回深色同理；
 *   ④ 基底固定（分片不带 autoLight）时系统浅色也照用默认那套；
 *   ⑤ 分片缺席（老宿主 / 夹具）回落按设置派生；之后同一个分片对象再到，必须重新注入（两条路径的守卫互相作废）。
 * 同一份设置下「照宿主 VM 写的文档」与「按设置派生写的文档」逐项相同，见 skinVmParityDom.test.ts。
 *
 * 一个文件只起一次入口：悬浮层子模块是模块级单例。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, sleep } from './fixtures/entry';
import {
  ALL_PROBE_KEYS,
  AUTO_FRAME,
  FIXED_FRAME,
  OVERLAY_DARK,
  OVERLAY_FIXED,
  OVERLAY_LIGHT,
  assertSkinApplied,
  stubSystemScheme,
} from './fixtures/skinVm';
import type { AppState, SkinFrameVM } from '../shared/contract/index.js';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

test('悬浮层按 state.skin.overlay 注入；跟随系统且系统浅色时切到 autoLight.overlay，并跟随系统深浅色变化', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    // overlay.html 的 <html data-host="overlay">（hostBodyHtml 只取 body）
    document.documentElement.dataset.host = 'overlay';
    const scheme = stubSystemScheme(window, false);

    // 写入计数：Storage 原型上的 setItem 必须在入口第一次访问它之前换掉（happy-dom 的 Storage 代理
    // 取出方法后不再回原型找）；原型各窗口共用，用完还原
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
    const resetWrites = (): void => {
      tokenWrites.length = 0;
      storageWrites.length = 0;
    };
    const errors: string[] = [];
    const origError = console.error;
    console.error = (...args: unknown[]): void => {
      errors.push(args.map((a) => (a instanceof Error ? a.message : String(a))).join(' '));
    };

    try {
      const bridge = fakeBridge<object>(baseState({ skin: AUTO_FRAME }));
      const mod = await importRenderer<OverlayModule>('overlay.js');
      const ov = mod.createOverlay(bridge.api);
      await ov.start();
      const show = (next: AppState): void => {
        bridge.push(next);
        ov.render();
      };
      const withSkin = (skin: SkinFrameVM | undefined, over: Partial<AppState> = {}): AppState => {
        const next: AppState = { ...bridge.state, ...over };
        if (skin) next.skin = skin;
        else delete next.skin;
        return next;
      };

      // ① 首帧
      assert.ok(scheme.listeners() >= 1, '悬浮层没订阅系统深浅色变化（跟随系统时换不了套）');
      assertSkinApplied(document, OVERLAY_DARK, '① 首帧（系统深色）', 'on');
      assert.ok(tokenWrites.includes('--hm-accent'), '首帧没经 setProperty 写令牌，计数不作数');
      assert.ok(storageWrites.includes('hm.skin.vars'), '首帧没写令牌缓存，计数不作数');

      // ② 守卫：同一个分片对象连推多帧（回合 / 先后手 / 穿透锁定在变）
      resetWrites();
      for (let i = 0; i < 6; i += 1) {
        show(
          withSkin(AUTO_FRAME, {
            game: { ...bridge.state.game, turn: 2 + i, myTurn: i % 2 === 0 },
            settings: { ...bridge.state.settings, clickThroughLocked: i % 2 === 0 },
          }),
        );
      }
      // get-state / renderer-ready 整份补发：分片换了对象、内容相同
      show(withSkin(JSON.parse(JSON.stringify(AUTO_FRAME)) as SkinFrameVM));
      // 只改皮肤设置、分片没变：悬浮层不再按设置自己派生
      show(
        withSkin(AUTO_FRAME, {
          settings: { ...bridge.state.settings, skinAccent: '#6a7fe0', overlayOpacity: 0.5 },
        }),
      );
      assert.deepEqual([...tokenWrites], [], '皮肤分片内容没变却重写了令牌');
      assert.deepEqual([...storageWrites], [], '皮肤分片内容没变却写了 localStorage');
      assertSkinApplied(document, OVERLAY_DARK, '② 守卫之后', 'on');

      // ③ 系统换到浅色：不推新帧，靠 change 订阅重渲染（rAF）
      scheme.setLight(true);
      scheme.fire();
      await sleep(60);
      assertSkinApplied(document, OVERLAY_LIGHT, '③ 系统浅色 → autoLight.overlay', 'off');
      // 换了套之后照样有守卫：同一分片、同一系统偏好的帧不写
      resetWrites();
      show(withSkin(AUTO_FRAME, { game: { ...bridge.state.game, turn: 20 } }));
      assert.deepEqual([...tokenWrites], [], '系统浅色下同一分片的帧重写了令牌');
      // 换回深色
      scheme.setLight(false);
      scheme.fire();
      await sleep(60);
      assertSkinApplied(document, OVERLAY_DARK, '③ 系统深色 → 默认那套', 'on');

      // ④ 基底固定：分片不带 autoLight，系统浅色也用默认那套
      scheme.setLight(true);
      show(withSkin(FIXED_FRAME));
      assertSkinApplied(document, OVERLAY_FIXED, '④ 基底固定 + 系统浅色', 'off');
      resetWrites();
      scheme.setLight(false);
      scheme.fire();
      await sleep(60);
      assert.deepEqual([...tokenWrites], [], '基底固定时系统换深浅色却重写了令牌');
      assertSkinApplied(document, OVERLAY_FIXED, '④ 基底固定 + 系统深色', 'off');

      // ⑤ 分片缺席 → 回落按设置派生（出厂 slate 深色），合成套的探针键全部清掉
      show(withSkin(undefined, { settings: { ...bridge.state.settings, skinAccent: '#3b8de0' } }));
      const html = document.documentElement;
      assert.equal(
        html.style.getPropertyValue('--hm-accent').trim(),
        '#3b8de0',
        '⑤ 没回落按设置派生',
      );
      for (const name of ALL_PROBE_KEYS) {
        assert.equal(html.style.getPropertyValue(name), '', `⑤ 回落后 ${name} 没清掉`);
      }
      // 同一个分片对象再到：VM 守卫已被回落那次作废，必须重新注入
      show(withSkin(AUTO_FRAME));
      assertSkinApplied(document, OVERLAY_DARK, '⑤ 回落之后分片再到', 'on');

      assert.deepEqual(
        errors.filter((e) => e.includes('applySkin')),
        [],
        `皮肤注入抛错：\n${errors.join('\n')}`,
      );
      await sleep(30);
    } finally {
      proto.setItem = origSet;
      style.setProperty = origProp;
      console.error = origError;
    }
  });
});
