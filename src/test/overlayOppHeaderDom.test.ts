/**
 * 对手面板头部（D2-04）：起真入口，量 `#opp-sub` 放不下时先删谁、HUD 胶囊的排列次序。
 *
 * 旧行为：副标题 chip 的保留优先级是「职业 1 < 昵称 2 < 历史 3 < 疑似套路 4」（数字小的先删），
 * 窄宽时先删职业和昵称，头部既没有职业也没有昵称，只剩一句「疑似：奥秘法（7）」。
 * 第 1 行的 HUD 胶囊组又 `flex: none` 不肯收缩，把标题「对手」挤到宽 0、末枚胶囊越出面板。
 *
 * happy-dom 不做布局：这里给 `#opp-sub` 装一个按字数估宽的 clientWidth / scrollWidth，
 * 只验「删的次序」这一段逻辑；胶囊折行隐藏靠 CSS（overlayUiLocks.test 锁声明、D2 截图量实效）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, GameVM, OppVM } from '../shared/contract/index.js';

const ZH = zhDict();

test('对手副标题窄宽时先删「疑似套路」与历史，职业 / 昵称留到最后；HUD 胶囊按可删次序排', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    // 按字数估宽：CJK 13px、其余 7px，chip 左右 padding + gap 共 10px
    const sub = document.getElementById('opp-sub') as unknown as HTMLElement;
    const width = (el: HTMLElement): number =>
      [...(el.textContent ?? '')].reduce((n, ch) => n + (/[一-鿿]/.test(ch) ? 13 : 7), 0) + 10;
    Object.defineProperty(sub, 'clientWidth', { configurable: true, get: () => 120 });
    Object.defineProperty(sub, 'scrollWidth', {
      configurable: true,
      get: () =>
        [...(sub.children as unknown as HTMLElement[])].reduce((n, el) => n + width(el), 0),
    });

    const initial: AppState = {
      ...baseOverlayState({ showOpponentPanel: true }),
      game: {
        inGame: true,
        turn: 7,
        myTurn: false,
        myThinkSec: 0,
        oppThinkSec: 0,
        gameType: 'GT_RANKED',
        oppHeroHp: 24,
        oppHeroArmor: 5,
      } as GameVM,
      opp: {
        klass: 'MAGE',
        name: '对面的人#1234',
        handSize: 6,
        deckCount: 18,
        played: [],
        summoned: [],
        hand: [],
        deck: [],
        archetype: { name: '奥秘法', matchedCount: 7 },
        history: { wins: 3, losses: 2 },
      } as unknown as OppVM,
      secrets: { count: 1, candidates: [] } as unknown as AppState['secrets'],
    };
    const host = await bootOverlay(window, initial);
    try {
      const chips = [...(sub.querySelectorAll('.sub-chip') as unknown as HTMLElement[])].map(
        (el) => el.textContent ?? '',
      );
      assert.ok(chips.includes(ZH['class.MAGE']!), `职业被删了：${JSON.stringify(chips)}`);
      assert.ok(chips.includes('对面的人'), `昵称被删了：${JSON.stringify(chips)}`);
      assert.ok(
        !chips.some((c) => c.startsWith('疑似')),
        `放不下时应先删「疑似套路」：${JSON.stringify(chips)}`,
      );
      // 完整信息仍在副标题的 tooltip 里
      assert.ok((sub.getAttribute('data-tip') ?? '').includes('奥秘法'));

      // 第 1 行：标题在、胶囊按「生命 → 牌库 → 手牌 → 奥秘」排——放不下时 CSS 折行藏掉的是
      // 队尾。奥秘数与奥秘框重复、手牌数还能数对手手牌标记的张数，两者先让；牌库数在底栏兜底被
      // IR2-F-19 去掉之后没有别的可见出口，排到手牌前面（NEW-overlay-02）
      assert.equal(document.getElementById('opp-title')?.textContent, ZH['overlay.opponent']);
      const pills = [
        ...(document.querySelectorAll('#opp-hp .hud-pill') as unknown as HTMLElement[]),
      ].map((el) => el.className.replace('hud-pill ', ''));
      assert.deepEqual(pills, ['hp', 'deck', 'hand', 'secret']);
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
