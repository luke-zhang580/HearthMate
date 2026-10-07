/**
 * WASM 批 3「皮肤单源」（w3-ts-overlay-skin）：独立面板窗（`overlay.html?panel=<name>`）与全屏悬浮层
 * 同表——取宿主皮肤分片里 `overlay` 那套（不是 `main`），`--panel-alpha` 用 VM 的钳制值；跟随系统且
 * 系统浅色时同样切到 `autoLight.overlay`。独立窗由 OS 合成、不打文字光晕（data-halo 恒 off）。
 *
 * 单独一个文件：悬浮层子模块是模块级单例，一个进程只能建一次窗。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, sleep } from './fixtures/entry';
import {
  AUTO_FRAME,
  OVERLAY_DARK,
  OVERLAY_LIGHT,
  assertSkinApplied,
  stubSystemScheme,
} from './fixtures/skinVm';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

test('独立面板窗 ?panel=deck：按 state.skin.overlay 注入，跟随系统且系统浅色时切到 autoLight.overlay', async () => {
  await withDom(hostBodyHtml('overlay'), async (ctx) => {
    ctx.window.happyDOM.setURL('http://localhost/overlay.html?panel=deck');
    ctx.document.documentElement.dataset.host = 'overlay';
    const scheme = stubSystemScheme(ctx.window, false);
    const bridge = fakeBridge<object>(baseState({ skin: AUTO_FRAME }));
    const mod = await importRenderer<OverlayModule>('overlay.js');
    const ov = mod.createOverlay(bridge.api);
    await ov.start();

    assert.ok(ctx.document.body.classList.contains('solo-panel'), '没进独立面板窗形态，用例不作数');
    assertSkinApplied(ctx.document, OVERLAY_DARK, '独立窗 · 系统深色', 'off');

    scheme.setLight(true);
    scheme.fire();
    await sleep(60);
    assertSkinApplied(ctx.document, OVERLAY_LIGHT, '独立窗 · 系统浅色', 'off');
    await sleep(30);
  });
});
