/**
 * r7-ui-b · IR2-G-26：悬浮层「未检测到卡组」卡（起真入口，按宿主的方式推帧）。
 *
 * 旧行为：无卡组态的状态行与教练行取同一个键 `waiting.noDeckCoach`，前 3 次出现时卡上把「在主窗
 * 粘贴卡组码」说两遍；卡组库明明有存货、工具条第一枚「卡组」就能直接换上，卡上却只给回主窗的出口。
 *
 * 悬浮层入口是页级单例：一个文件只起一次入口。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, GameVM } from '../shared/contract/index.js';

const ZH = zhDict();

const inGame = (turn: number): GameVM =>
  ({ inGame: true, turn, myTurn: false, myThinkSec: 0, oppThinkSec: 0 }) as GameVM;

const SAVED = {
  id: 'd1',
  name: '冰法',
  code: 'AAECAR8AAAA=',
  klass: 'MAGE',
  tags: [],
  notes: '',
  createdAt: 1,
  updatedAt: 1,
};

test('IR2-G-26：无卡组态状态行与教练行不再同文；卡组库有存货时教练行指向工具条「卡组」', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = baseOverlayState({ overlayPreview: true, overlayHintsSeen: 0 });
    const host = await bootOverlay(window, initial);
    try {
      const card = (): HTMLElement => document.getElementById('deck-waiting') as HTMLElement;
      const stateText = (): string => (card().querySelector('.state')?.textContent ?? '').trim();
      const coachText = (): string => (card().querySelector('.coach')?.textContent ?? '').trim();

      // 卡组库里有一套：进无卡组态时后台拉一次库，回来后教练行换成「用工具条『卡组』换上…」
      host.reply('deck_lib_list', [SAVED]);
      await host.push((s) => ({ ...s, deck: null, game: inGame(2) }));
      await host.settle();
      assert.equal(document.body.dataset.phase, 'nodeck', '前提：局内无卡组');
      assert.equal(card().classList.contains('hidden'), false);
      assert.equal(card().querySelector('.head .t')?.textContent, ZH['waiting.noDeck']);
      assert.notEqual(stateText(), coachText(), '状态行与教练行说的是同一句话');
      assert.equal(stateText(), ZH['waiting.noDeckState']);
      assert.equal(coachText(), ZH['waiting.noDeckCoachLib']);

      // 库被清空（工具条「卡组」弹层重新拉库拿到空表）：教练行退回「在主窗粘贴卡组码」
      host.reply('deck_lib_list', []);
      (document.getElementById('deck-tool-deck') as HTMLElement).click();
      await host.settle();
      await host.push((s) => ({ ...s, game: inGame(3) }));
      assert.equal(coachText(), ZH['waiting.noDeckCoach']);
      assert.notEqual(stateText(), coachText());

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
