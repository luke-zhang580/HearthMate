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

interface AnchorLike {
  h: 'left' | 'right' | 'center';
  x: number;
  y: number;
}
interface FrameModule {
  initOverlayFrame(host: Record<string, unknown>): void;
  positionPanel(
    panel: HTMLElement,
    pos: { x: number; y: number; anchor?: AnchorLike },
    defX: number,
    defY: number,
    width?: number,
  ): { x: number; y: number } | null;
  migrateLegacyPositions(
    s: Record<string, unknown>,
    jobs: { key: string; el: HTMLElement | null; width: number; mode: 'edge' | 'center' }[],
  ): void;
  applySize(panel: HTMLElement, size: { w: number; h: number }, top?: number): void;
  bindDrag(panel: HTMLElement, key: string, handle?: HTMLElement): void;
  bindResize(panel: HTMLElement, key: string): void;
  isPointerHeld(el: HTMLElement): boolean;
  measureContentH(body: HTMLElement): number;
  PENDING_ECHO_TIMEOUT_MS: number;
}
interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

/**
 * 设视口并同步渲染层读的裸全局。fixtures/dom 按「值」把窗口属性搬到 globalThis，
 * `innerWidth` / `innerHeight` 只在进 withDom 那一刻取一次（happy-dom 缺省 1024×768）：
 * 只调 setViewport 的话渲染层仍读到旧值。锚点换算与自动基准缩放都吃这两个数（D-7 / UI-06）。
 */
function viewport(
  win: { happyDOM: { setViewport(v: { width: number; height: number }): void } },
  width: number,
  height: number,
): void {
  win.happyDOM.setViewport({ width, height });
  Object.assign(globalThis, { innerWidth: width, innerHeight: height });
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
    viewport(win, 1920, 1080);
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
    // D-7：像素照写（旧构建读它），另带锚边 + 比例——面板中线 540 < 960 → 贴左，
    // x = 400 / 1920、y = 300 / 1080，五位小数
    assert.deepEqual(writes.at(-1), {
      overlayPosDeck: { x: 400, y: 300, anchor: { h: 'left', x: 0.20833, y: 0.27778 } },
    });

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
    viewport(win, 1920, 1080);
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
    viewport(win, 1920, 1080);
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
    const sent = writes.at(-1) as {
      overlaySizeDeck: { w: number; h: number };
      overlayPosDeck?: { x: number; y: number; anchor?: AnchorLike };
    };
    assert.equal(sent.overlaySizeDeck.w, 320);
    // D-7：拉伸同时按新宽重记位置锚点——贴右的面板拉宽后左缘不动，下一帧不往左跳
    assert.ok(sent.overlayPosDeck?.anchor, '拉伸提交没有一并重记位置锚点');
    frame.applySize(panel, { w: 280, h: -1 });
    assert.equal(panel.style.width, '320px', '松手后宽度闪回旧值');
    frame.applySize(panel, sent.overlaySizeDeck);
    frame.applySize(panel, { w: 300, h: -1 });
    assert.equal(panel.style.width, '300px', '回显之后设置值应重新生效');
  });
});

test('锁定穿透态（D-8 / D-12）：按住 Alt 落到面板上的指针不开始拖拽、不开始拉伸', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId, query }) => {
    viewport(win, 1920, 1080);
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

    // 解锁后照常可拖（校准在解锁态做）；拖动中画避让区（UX-1），松手收起
    settings.clickThroughLocked = false;
    down(head, 110, 110);
    assert.equal(frame.isPointerHeld(panel), true, '解锁后应能拖');
    assert.equal(doc.documentElement.dataset.dragging, 'true', '拖动中要打 data-dragging');
    up();
    assert.equal(frame.isPointerHeld(panel), false);
    assert.equal(doc.documentElement.dataset.dragging, undefined, '松手要收起避让区');
  });
});

test('D-7：带锚点的位置换分辨率后仍贴原来那条边（旧版绝对像素会被夹到屏内某处）', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId }) => {
    viewport(win, 1920, 1080);
    const { frame } = await setup(doc);
    const panel = byId('deck-panel');
    layoutFromStyle(panel);
    // 1080p 上贴右、离右缘 28px、上缘 110px 的我方面板
    const saved = { x: 1612, y: 110, anchor: { h: 'right' as const, x: 0.01458, y: 0.10185 } };
    frame.positionPanel(panel, saved, 0, 0, 280);
    assert.equal(panel.style.left, '1612px');
    assert.equal(panel.style.top, '110px');
    // 换到 1280×720（自动基准 0.8 → 屏上宽 224）：仍贴右、离右缘约 19px，上缘按比例 73px
    viewport(win, 1280, 720);
    frame.positionPanel(panel, saved, 0, 0, 224);
    assert.equal(panel.style.left, '1037px');
    assert.equal(panel.style.top, '73px');
    // 对照：同一个旧像素值在 1280 宽上被夹到 1220——右边 164px 跑出屏外
    frame.positionPanel(panel, { x: 1612, y: 110 }, 0, 0, 224);
    assert.equal(panel.style.left, '1220px');
  });
});

test('D-7：旧像素位置在可信客户区里迁移一次（原 x / y 照留），刚拖过 / 已有锚点的键不迁', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId }) => {
    viewport(win, 1920, 1080);
    const { frame, writes } = await setup(doc);
    const deck = byId('deck-panel');
    const opp = byId('opp-panel');
    layoutFromStyle(deck);
    layoutFromStyle(opp);
    const s = {
      overlayPosDeck: { x: 1600, y: 120 },
      overlayPosOpp: { x: -1, y: -1 },
      overlayPosBg: { x: 30, y: 100, anchor: { h: 'left', x: 0.01563, y: 0.09259 } },
    };
    const jobs = [
      { key: 'overlayPosDeck', el: deck, width: 280, mode: 'edge' as const },
      { key: 'overlayPosOpp', el: opp, width: 280, mode: 'edge' as const },
      { key: 'overlayPosBg', el: null, width: 280, mode: 'edge' as const },
    ];
    frame.migrateLegacyPositions(s, jobs);
    // 只有旧像素那一项要写；哨兵（用缺省）与已有锚点的不动
    assert.deepEqual(writes, [
      {
        overlayPosDeck: { x: 1600, y: 120, anchor: { h: 'right', x: 0.02083, y: 0.11111 } },
      },
    ]);
    // 每键每会话至多一次：回显之前的下一帧不重复写
    frame.migrateLegacyPositions(s, jobs);
    assert.equal(writes.length, 1);
  });
});

test('IR2-F-14：标题栏原地单击（位移 < 3px）不挪面板、不提交落位；位移够了照常拖、照常提交', async () => {
  await withDom(HTML, async ({ window: win, document: doc, byId }) => {
    viewport(win, 1920, 1080);
    const { frame, writes } = await setup(doc);
    const panel = byId('deck-panel');
    const head = byId('deck-head');
    layoutFromStyle(panel);
    frame.bindDrag(panel, 'overlayPosDeck');
    // 没拖过的面板（{-1,-1} = 用缺省）落在缺省位置
    frame.positionPanel(panel, { x: -1, y: -1 }, 1634, 108);
    assert.equal(panel.style.left, '1634px');
    const down = (x: number, y: number): void => {
      head.dispatchEvent(
        new win.PointerEvent('pointerdown', {
          bubbles: true,
          button: 0,
          buttons: 1,
          clientX: x,
          clientY: y,
        }),
      );
    };
    const move = (x: number, y: number): void => {
      doc.dispatchEvent(
        new win.PointerEvent('pointermove', { bubbles: true, buttons: 1, clientX: x, clientY: y }),
      );
    };
    const up = (): void => {
      doc.dispatchEvent(new win.PointerEvent('pointerup', { bubbles: true, buttons: 0 }));
    };

    // 单击：按下 → 手抖 2px → 抬起。面板不动、设置不写（此前 {-1,-1} 被改写成像素 + 锚点并落盘）
    down(1700, 122);
    move(1702, 123);
    assert.equal(panel.style.left, '1634px', '门槛以内不该挪面板');
    up();
    assert.equal(frame.isPointerHeld(panel), false);
    assert.deepEqual(writes, [], '标题栏原地单击提交了一次落位');

    // 位移过门槛：照常跟手、松手提交
    down(1700, 122);
    move(1690, 122);
    assert.equal(panel.style.left, '1624px');
    up();
    assert.equal(writes.length, 1);
    assert.ok('overlayPosDeck' in writes[0]!, `提交的键不对：${JSON.stringify(writes[0])}`);
  });
});

test('IR2-F-06：内容高只量可见子元素——首尾 display:none 的等待卡 / 空宿主不再把自然高量成 ≈ 内距', async () => {
  await withDom(
    '<div id="deck-panel"></div><div id="opp-panel"></div>' +
      '<div class="panel-body" id="body" style="padding-top: 4px; padding-bottom: 4px">' +
      '<div class="waiting-card" id="w" style="display: none"></div>' +
      '<div id="a"></div><div id="b"></div>' +
      '<div class="empty-slot sec-host" id="z" style="display: none"></div></div>',
    async ({ document: doc, byId }) => {
      const { frame } = await setup(doc);
      const fake = (id: string, top: number, height: number): void => {
        Object.defineProperties(byId(id), {
          offsetTop: { get: () => top },
          offsetHeight: { get: () => height },
        });
      };
      // 隐藏节点的 offsetTop / offsetHeight 都是 0（浏览器口径）；可见两段 4..184、184..244
      fake('w', 0, 0);
      fake('a', 4, 180);
      fake('b', 184, 60);
      fake('z', 0, 0);
      assert.equal(frame.measureContentH(byId('body')), 248, '自然高应为可见跨度 240 + 内距 8');
    },
  );
});
