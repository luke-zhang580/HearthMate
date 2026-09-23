/**
 * 独立面板窗（`overlay.html?panel=<name>`）的入口行为（D1-14）：`?panel=` 由 createOverlay
 * 在建窗时读取（原为 import 期模块常量）。锁住 P1-2 / §6.14 的窗壳口径——只留自己那块、
 * 进 `body.solo-panel`、不设穿透锁标记、锁定按钮藏起。
 *
 * 单独一个文件：悬浮层子模块是模块级单例，一个进程只能建一次窗。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { baseState, fakeBridge, sleep } from './fixtures/entry';

interface OverlayModule {
  createOverlay(api: unknown): { start(): Promise<void>; render(): void };
}

test('独立面板窗 ?panel=opp：只留对手面板、body.solo-panel、无锁定标记与锁定按钮', async () => {
  await withDom(hostBodyHtml('overlay'), async (ctx) => {
    ctx.window.happyDOM.setURL('http://localhost/overlay.html?panel=opp');
    const bridge = fakeBridge<object>(baseState({ game: { inGame: true, turn: 3, myTurn: true } }));
    const mod = await importRenderer<OverlayModule>('overlay.js');
    await mod.createOverlay(bridge.api).start();

    const el = (sel: string): HTMLElement => ctx.query<HTMLElement>(sel);
    assert.ok(ctx.document.body.classList.contains('solo-panel'));
    assert.equal(el('#opp-panel').classList.contains('hidden'), false, '对手面板应显示');
    for (const other of ['#deck-panel', '#bg-panel']) {
      assert.ok(el(other).classList.contains('hidden'), `${other} 在 opp 独立窗里应隐藏`);
    }
    const html = ctx.document.documentElement as unknown as HTMLElement;
    assert.equal(html.dataset.locked, undefined, '独立窗没有全屏穿透层，不该写锁定标记');
    assert.ok(
      el('#opp-panel [data-tool="lock"]').classList.contains('hidden'),
      '独立窗的锁定按钮应藏起',
    );
    await sleep(30);
  });
});
