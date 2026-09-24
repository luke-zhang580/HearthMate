/**
 * 悬浮层等待态（§6.13）的接线测试：起真入口，按宿主的方式推帧（D2-03）。
 *
 * 旧行为：`#deck-waiting` 静态放在 `#deck-body` 里，`applyPhase` 填好等待卡并上报
 * `overlay_hint_shown` 之后，同一帧的 `renderDeckPanel` 执行 `body.innerHTML = ''` 把它删掉；
 * 此后每帧 `getElementById('deck-waiting')` 都是 null 早退，`body[data-phase=waiting]` 又把
 * 其余子节点全藏起来——状态页「预览悬浮层」与局外的独立卡组窗只剩标题和底栏，
 * 教练提示计数照涨，满 3 次后永久不再出现，用户一次都没看到。
 *
 * 这里锁三件事：等待卡活过面板重建并且可见；提示只在真显示时上报；独立卡组窗同样成立。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM, GameVM } from '../shared/contract/index.js';

const ZH = zhDict();

const game = (p: Partial<GameVM>): GameVM =>
  ({ inGame: false, turn: 0, myTurn: false, myThinkSec: 0, oppThinkSec: 0, ...p }) as GameVM;

function deckOf(n: number): DeckVM {
  const cards = Array.from(
    { length: n },
    (_, i) =>
      ({ cardId: `CARD_${i}`, cost: i % 8, name: `卡牌${i}`, remaining: 2, initial: 2 }) as CardVM,
  );
  return {
    name: '冰法',
    source: 'manual',
    code: 'AAECAR8AAAA=',
    unknownCount: 0,
    sideboards: [],
    createdCards: [],
    cards,
    totalRemaining: n * 2,
    handSize: 0,
    topKnown: [],
    bottomKnown: [],
  } as unknown as DeckVM;
}

function waitingCard(doc: { getElementById(id: string): unknown }): HTMLElement | null {
  return doc.getElementById('deck-waiting') as HTMLElement | null;
}

test('预览悬浮层：等待卡活过面板重建且可见，教练提示只在真显示时上报', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = {
      ...baseOverlayState({ overlayPreview: true, overlayHintsSeen: 0 }),
      deck: deckOf(12),
    };
    const host = await bootOverlay(window, initial);
    try {
      // 首帧之后再推两帧（场景变化 + 无关计数变化），面板每帧都会重建
      await host.push((s) => ({ ...s, hs: { ...s.hs, scene: 'COLLECTIONMANAGER' } }));
      await host.push((s) => ({ ...s, matchesRevision: s.matchesRevision + 1 }));

      assert.equal(document.body.dataset.phase, 'waiting');
      const card = waitingCard(document);
      assert.ok(card, '#deck-waiting 被面板重建删掉了（D2-03）');
      assert.equal(
        card.parentElement?.id,
        'deck-body',
        '等待卡应仍在 #deck-body 里（§6.13「加节点于 body 内」）',
      );
      assert.ok(!card.classList.contains('hidden'), '等待卡不可见');
      assert.equal(card.querySelector('.head .t')?.textContent, ZH['waiting.title']);
      assert.equal(card.querySelectorAll('.coach > div').length, 3, '三行教练提示没渲染');
      const stateText = card.querySelector('.state')?.textContent ?? '';
      assert.ok(stateText.includes(ZH['waiting.running']!));
      // IR-H-05：场景要本地化回显（「收藏」），不能原样拼内部枚举「COLLECTIONMANAGER」上屏
      assert.ok(stateText.includes(ZH['scene.COLLECTIONMANAGER']!), stateText);
      assert.ok(!stateText.includes('COLLECTIONMANAGER'), stateText);
      // 列表内容在等待态下被 CSS 藏起来，但节点本身必须还在（切回对局不闪白）
      assert.ok(document.querySelector('#deck-body .row[data-deck-main]'), '主列表没有建出来');
      assert.equal(host.count('overlay_hint_shown'), 1, '一次等待态只上报一次');

      // 热键藏起卡组面板 → 新起一轮等待态（预览关一下再开）：这一轮等待卡没人看得见，不能上报。
      // （IR-F-18 起热键收起只管本局，进一局就复位，所以这里不再靠「进一局再回到局外」起新一轮）
      await host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'deck' });
      assert.ok(document.querySelector('#deck-panel')?.classList.contains('hidden'));
      await host.push((s) => ({ ...s, settings: { ...s.settings, overlayPreview: false } }));
      assert.equal(document.body.dataset.phase, undefined);
      await host.push((s) => ({ ...s, settings: { ...s.settings, overlayPreview: true } }));
      assert.equal(document.body.dataset.phase, 'waiting');
      assert.ok(document.querySelector('#deck-panel')?.classList.contains('hidden'));
      assert.equal(host.count('overlay_hint_shown'), 1, '面板藏着也上报了教练提示');

      // 面板重新露出来：这才算显示过一次
      await host.emit('overlay-hotkey', { action: 'toggle-panel', panel: 'deck' });
      assert.ok(!document.querySelector('#deck-panel')?.classList.contains('hidden'));
      assert.ok(waitingCard(document) && !waitingCard(document)!.classList.contains('hidden'));
      assert.equal(host.count('overlay_hint_shown'), 2);

      // 局内无卡组（nodeck）复用同一张卡：换图标 / 标题，#turn-line 仍在
      await host.push((s) => ({ ...s, deck: null, game: game({ inGame: true, turn: 2 }) }));
      assert.equal(document.body.dataset.phase, 'nodeck');
      assert.equal(
        waitingCard(document)?.querySelector('.head .t')?.textContent,
        ZH['waiting.noDeck'],
      );

      // 对局里有卡组：阶段清掉，等待卡收起
      await host.push((s) => ({ ...s, deck: deckOf(12), game: game({ inGame: true, turn: 3 }) }));
      assert.equal(document.body.dataset.phase, undefined);
      assert.ok(waitingCard(document)?.classList.contains('hidden'));

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
