/**
 * IR-F-01（P1）：未锁定态冷启动时穿透矩形必须上报。
 *
 * Tauri 宿主按前端上报的可交互矩形做 60 fps 命中测试（hm-app policy::click_through_should_ignore），
 * 矩形为空一律穿透；而宿主建窗即 `set_ignore_cursor_events(true)`，穿透态下 webview 收不到任何
 * 指针事件。旧实现里矩形上报器（tauri/api.ts 的 MutationObserver）只在第一次 `overlaySetIgnore`
 * 时启动，而未锁定冷启动那一帧 `syncClickThroughLock(false)` 不调它、首个指针事件又永远等不来——
 * 死锁：整个会话面板拖不动、工具条点不了、卡图悬停与奥秘排除全部无效。
 *
 * 这里起真入口（fixtures/overlayHost 的 Tauri 替身），不派发任何指针事件，只推几帧 state，
 * 断言宿主收到了带卡组面板矩形的 `overlay_set_ignore`，且面板变化后矩形跟着更新。
 * 入口一个进程只能起一次，故单独一个文件。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM } from '../shared/contract/index.js';

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** happy-dom 没有布局：给节点一块固定矩形，矩形上报才有东西可报 */
function stubRect(el: unknown, r: Rect): void {
  (el as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => ({
    left: r.x,
    top: r.y,
    width: r.w,
    height: r.h,
    right: r.x + r.w,
    bottom: r.y + r.h,
    x: r.x,
    y: r.y,
  });
}

test('IR-F-01：未锁定冷启动、不碰鼠标也上报穿透矩形（含 #deck-panel），面板变化后矩形跟着更新', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const deckPanel = document.getElementById('deck-panel');
    assert.ok(deckPanel, '宿主 HTML 缺 #deck-panel');
    stubRect(deckPanel, { x: 1612, y: 110, w: 280, h: 600 });

    const cards = [
      { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 },
      { cardId: 'CS2_024', cost: 2, name: '寒冰箭', remaining: 2, initial: 2 },
    ] as CardVM[];
    const initial: AppState = {
      ...baseOverlayState({ clickThroughLocked: false, overlayPreview: true }),
      deck: {
        name: '冰法',
        source: 'manual',
        unknownCount: 0,
        sideboards: [],
        createdCards: [],
        cards,
        totalRemaining: 4,
        handSize: 0,
        topKnown: [],
        bottomKnown: [],
      } as unknown as DeckVM,
    };
    const host = await bootOverlay(window, initial);
    try {
      // 推几帧 state，全程不派发任何指针事件（宿主穿透态下 webview 本来就收不到）
      for (let i = 1; i <= 3; i += 1) {
        await host.push((s) => ({ ...s, matchesRevision: i }));
      }
      const payloads = (): { ignore: boolean; rects: Rect[] }[] =>
        host.calls
          .filter((c) => c.cmd === 'overlay_set_ignore')
          .map((c) => c.args?.payload as { ignore: boolean; rects: Rect[] });
      assert.ok(
        payloads().length >= 1,
        '冷启动从未上报穿透矩形：宿主对空矩形恒穿透，悬浮层整会话点不到、拖不动',
      );
      const first = payloads().at(-1)!;
      assert.ok(
        first.rects.some((r) => r.x === 1612 && r.y === 110 && r.w === 280 && r.h === 600),
        `上报的矩形里没有卡组面板：${JSON.stringify(first.rects)}`,
      );

      // 面板移动 / 显隐之后矩形随之更新（上报器已在观察 DOM，不等指针事件）
      stubRect(deckPanel, { x: 1500, y: 140, w: 280, h: 600 });
      deckPanel.classList.add('ir-f-01-moved');
      await host.settle();
      const moved = payloads().at(-1)!;
      assert.ok(
        moved.rects.some((r) => r.x === 1500 && r.y === 140),
        `面板移动后矩形没更新：${JSON.stringify(moved.rects)}`,
      );
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
