/**
 * 悬浮层拖动 / 缩放期间的落位（改进计划 UI-04）。
 *
 * 旧行为：每帧 render 都按设置值重写面板 left/top/width，而设置值要等 pointerup 提交、
 * 主进程回显之后才变——拖动中面板被一帧一帧拽回旧位置，松手那一下又闪回旧位。
 *
 * 这里在 happy-dom 里跑真 overlayFrame：真实派发 pointerdown / pointermove / pointerup，
 * 中途穿插 render 同款的 positionPanel / applySize 调用，断言面板停在指针给的位置上。
 * happy-dom 不做布局，offsetLeft / offsetTop / offsetWidth 按行内样式读回（与浏览器里
 * 绝对定位面板的读数同义）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

interface FrameModule {
  initOverlayFrame(host: Record<string, unknown>): void;
  positionPanel(
    panel: HTMLElement,
    pos: { x: number; y: number },
    defX: number,
    defY: number,
  ): { x: number; y: number } | null;
  applySize(panel: HTMLElement, size: { w: number; h: number }, top?: number): void;
  bindDrag(panel: HTMLElement, key: string, handle?: HTMLElement): void;
  bindResize(panel: HTMLElement, key: string): void;
  isPointerHeld(el: HTMLElement): boolean;
  PENDING_ECHO_TIMEOUT_MS: number;
}
interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/** 让 offset* 读行内样式：happy-dom 没有布局引擎，缺这层 commitDrag 读到的永远是 0 */
function layoutFromStyle(el: HTMLElement): void {
  const px = (v: string): number => Number.parseFloat(v) || 0;
  Object.defineProperties(el, {
    offsetLeft: { get: () => px(el.style.left) },
    offsetTop: { get: () => px(el.style.top) },
    offsetWidth: { get: () => px(el.style.width) || 280 },
    offsetHeight: { get: () => px(el.style.height) || 300 },
  });
}

async function setup(doc: unknown) {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  const settings: Record<string, unknown> = { overlayScale: 1, clickThroughLocked: false };
  ctx.initSharedState(() => ({ settings }));
  const frame = await importRenderer<FrameModule>('overlayFrame.js', { fresh: true });
  const writes: Record<string, unknown>[] = [];
  const d = doc as { getElementById(id: string): HTMLElement };
  frame.initOverlayFrame({
    soloPanel: null,
    api: {
      setSetting: (patch: Record<string, unknown>) => {
        writes.push(patch);
        return Promise.resolve({ ok: true });
      },
      overlaySetIgnore: () => Promise.resolve(),
    },
    deckPanel: d.getElementById('deck-panel'),
    oppPanel: d.getElementById('opp-panel'),
  });
  return { frame, writes, settings };
}

const HTML =
  '<div id="deck-panel" class="panel"><div class="panel-header" id="deck-head"></div>' +
  '<div class="resize-grip"></div></div><div id="opp-panel" class="panel"></div>';

test('拖动中每帧 render 不把面板拽回旧设置值；松手到回显之前也不闪回', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId }) => {
    win.happyDOM.setViewport({ width: 1920, height: 1080 });
    const { frame, writes } = await setup(doc);
    const panel = byId('deck-panel');
    const head = byId('deck-head');
    layoutFromStyle(panel);
    frame.bindDrag(panel, 'overlayPosDeck');

    const saved = { x: 100, y: 100 };
    frame.positionPanel(panel, saved, 0, 0);
    assert.equal(panel.style.left, '100px');

    head.dispatchEvent(
      new win.PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        buttons: 1,
        clientX: 110,
        clientY: 110,
      }),
    );
    assert.equal(frame.isPointerHeld(panel), true);
    doc.dispatchEvent(
      new win.PointerEvent('pointermove', {
        bubbles: true,
        buttons: 1,
        clientX: 410,
        clientY: 310,
      }),
    );
    assert.equal(panel.style.left, '400px');
    assert.equal(panel.style.top, '300px');

    // 拖动中来一帧 state 推送：设置里还是旧位置，面板不得被拽回去
    frame.positionPanel(panel, saved, 0, 0);
    assert.equal(panel.style.left, '400px', '拖动中 render 回写了旧位置');
    assert.equal(panel.style.top, '300px');

    doc.dispatchEvent(
      new win.PointerEvent('pointerup', { bubbles: true, buttons: 0, clientX: 410, clientY: 310 }),
    );
    assert.equal(frame.isPointerHeld(panel), false);
    assert.deepEqual(writes.at(-1), { overlayPosDeck: { x: 400, y: 300 } });

    // 松手后、回显之前：state 仍是旧值，面板不闪回
    frame.positionPanel(panel, saved, 0, 0);
    assert.equal(panel.style.left, '400px', '松手后闪回了旧位置');

    // 回显到达（同值）→ 记忆清除；此后设置值再变（如「重置布局」）照常生效
    frame.positionPanel(panel, { x: 400, y: 300 }, 0, 0);
    frame.positionPanel(panel, { x: 50, y: 60 }, 0, 0);
    assert.equal(panel.style.left, '50px');
    assert.equal(panel.style.top, '60px');
  });
});

test('提交值等不到回显（主进程拒写 / 夹取）时超时让位给设置值，不永久压住', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId }) => {
    win.happyDOM.setViewport({ width: 1920, height: 1080 });
    const { frame } = await setup(doc);
    const panel = byId('deck-panel');
    const head = byId('deck-head');
    layoutFromStyle(panel);
    frame.bindDrag(panel, 'overlayPosDeck');
    frame.positionPanel(panel, { x: 100, y: 100 }, 0, 0);
    head.dispatchEvent(
      new win.PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        buttons: 1,
        clientX: 100,
        clientY: 100,
      }),
    );
    doc.dispatchEvent(
      new win.PointerEvent('pointermove', {
        bubbles: true,
        buttons: 1,
        clientX: 200,
        clientY: 200,
      }),
    );
    doc.dispatchEvent(new win.PointerEvent('pointerup', { bubbles: true, buttons: 0 }));

    const realNow = Date.now;
    try {
      Date.now = () => realNow() + frame.PENDING_ECHO_TIMEOUT_MS + 1;
      frame.positionPanel(panel, { x: 100, y: 100 }, 0, 0);
    } finally {
      Date.now = realNow;
    }
    assert.equal(panel.style.left, '100px', '超时后仍压着本地提交值');
  });
});

test('拉伸中 applySize 不回写宽度；松手后按提交尺寸保持到回显', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId, query }) => {
    win.happyDOM.setViewport({ width: 1920, height: 1080 });
    const { frame, writes } = await setup(doc);
    const panel = byId('deck-panel');
    layoutFromStyle(panel);
    panel.style.width = '280px';
    frame.bindResize(panel, 'overlaySizeDeck');
    const grip = query('.resize-grip');

    grip.dispatchEvent(
      new win.PointerEvent('pointerdown', {
        bubbles: true,
        button: 0,
        buttons: 1,
        clientX: 500,
        clientY: 500,
      }),
    );
    doc.dispatchEvent(
      new win.PointerEvent('pointermove', {
        bubbles: true,
        buttons: 1,
        clientX: 540,
        clientY: 500,
      }),
    );
    assert.equal(panel.style.width, '320px');

    frame.applySize(panel, { w: 280, h: -1 });
    assert.equal(panel.style.width, '320px', '拉伸中 render 把宽度写回了旧值');

    doc.dispatchEvent(new win.PointerEvent('pointerup', { bubbles: true, buttons: 0 }));
    const sent = writes.at(-1) as { overlaySizeDeck: { w: number; h: number } };
    assert.equal(sent.overlaySizeDeck.w, 320);
    frame.applySize(panel, { w: 280, h: -1 });
    assert.equal(panel.style.width, '320px', '松手后宽度闪回旧值');
    frame.applySize(panel, sent.overlaySizeDeck);
    frame.applySize(panel, { w: 300, h: -1 });
    assert.equal(panel.style.width, '300px', '回显之后设置值应重新生效');
  });
});

test('锁定穿透态（D-8 / D-12）：按住 Alt 落到面板上的指针不开始拖拽、不开始拉伸', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId, query }) => {
    win.happyDOM.setViewport({ width: 1920, height: 1080 });
    const { frame, writes, settings } = await setup(doc);
    const panel = byId('deck-panel');
    const head = byId('deck-head');
    layoutFromStyle(panel);
    panel.style.width = '280px';
    frame.bindDrag(panel, 'overlayPosDeck');
    frame.bindResize(panel, 'overlaySizeDeck');
    frame.positionPanel(panel, { x: 100, y: 100 }, 0, 0);
    const down = (el: HTMLElement, x: number, y: number): void => {
      el.dispatchEvent(
        new win.PointerEvent('pointerdown', {
          bubbles: true,
          button: 0,
          buttons: 1,
          clientX: x,
          clientY: y,
        }),
      );
    };
    const up = (): void => {
      doc.dispatchEvent(new win.PointerEvent('pointerup', { bubbles: true, buttons: 0 }));
    };

    // 锁定：宿主只在按住 Alt 时让指针落到面板上——那是看说明用的，不是校准
    settings.clickThroughLocked = true;
    down(head, 110, 110);
    assert.equal(frame.isPointerHeld(panel), false, '锁定态开始了拖拽');
    up();
    down(query('.resize-grip'), 380, 400);
    assert.equal(frame.isPointerHeld(panel), false, '锁定态开始了拉伸');
    up();
    assert.equal(writes.length, 0, '锁定态不得写位置 / 尺寸');

    // 解锁后照常可拖（校准在解锁态做）
    settings.clickThroughLocked = false;
    down(head, 110, 110);
    assert.equal(frame.isPointerHeld(panel), true, '解锁后应能拖');
    up();
    assert.equal(frame.isPointerHeld(panel), false);
  });
});
