/**
 * 独立卡组窗（`?panel=deck`，「独立面板窗口（双屏推荐）」）的局间等待态（D2-03）。
 *
 * 与预览同一条路径（`applyPhase` 的 previewable = 预览 || 独立窗），但独立窗是**每个局间**
 * 都会看到的：旧实现下它每局结束后都只剩标题和底栏。单独一个用例文件，因为入口一个进程
 * 只能起一次（见 fixtures/overlayHost.ts）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM } from '../shared/contract/index.js';

const ZH = zhDict();

test('独立卡组窗局外：等待卡在、可见，提示上报一次；卡组列表仍建好备用', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const cards = [
      { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 },
      { cardId: 'CS2_024', cost: 2, name: '寒冰箭', remaining: 2, initial: 2 },
    ] as CardVM[];
    const initial: AppState = {
      ...baseOverlayState({ overlayPreview: false, extraWindows: true, overlayHintsSeen: 1 }),
      hs: { processRunning: false, updateSourceConfigured: false } as AppState['hs'],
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
    const host = await bootOverlay(window, initial, { query: 'panel=deck' });
    try {
      await host.push((s) => ({ ...s, matchesRevision: 1 }));
      await host.push((s) => ({ ...s, matchesRevision: 2 }));
      assert.ok(document.body.classList.contains('solo-panel'), '没进独立面板模式');
      assert.equal(document.body.dataset.phase, 'waiting');
      const card = document.getElementById('deck-waiting') as HTMLElement | null;
      assert.ok(card, '#deck-waiting 被面板重建删掉了（D2-03）');
      assert.ok(!card.classList.contains('hidden'));
      // 炉石没开：状态行走 warn 文案
      assert.ok(
        (card.querySelector('.state')?.textContent ?? '').includes(ZH['waiting.notRunning']!),
      );
      assert.ok(card.querySelector('.state')?.classList.contains('warn'));
      assert.equal(host.count('overlay_hint_shown'), 1);
      assert.equal(document.querySelectorAll('#deck-body .row[data-deck-main]').length, 2);
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
