/**
 * 地下竞技场辅助（WP-4D，F1-06）：起真悬浮层入口，推一段选秀 → 重抽改牌 → 竞技场对局。
 *
 * - (a) 传说组三选一：舞台每张父卡多一格「整组 均 / 低」，只有部分组员有数据时补「2/3」；
 * - (b) 重抽：三选一下面多一行「可考虑替换」；改牌阶段没有三选一时，舞台给这一行而不是
 *   「读不到候选」原因胶囊；措辞是建议（「可考虑替换」），不是定论；
 * - (c) 竞技场对局：对手面板多一段「传说组 · 本机学习」，列出同组还没见到的牌、行尾写「未见」。
 *
 * 一个文件只起一次入口（`fixtures/overlayHost` 的约束），所以四段都在同一个窗口里推。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type {
  AppState,
  ArenaOfferCard,
  ArenaRedraftVM,
  GameVM,
  OppVM,
} from '../shared/contract/index.js';

const ZH = zhDict();

function offerCard(over: Partial<ArenaOfferCard>): ArenaOfferCard {
  return { cardId: 'X', name: 'X', cost: 1, n: 5000, ...over } as ArenaOfferCard;
}

const REDRAFT: ArenaRedraftVM = {
  runId: 'r1',
  replaceN: 5,
  cards: [
    { cardId: 'W1', name: '弱卡一', cost: 2, count: 2, score: 41, replaceCount: 2 },
    { cardId: 'W2', name: '弱卡二', cost: 3, count: 1, score: 42, replaceCount: 1 },
    { cardId: 'S1', name: '强卡', cost: 4, count: 1, score: 60 },
  ],
};

test('传说组整组分、重抽「可考虑替换」、对手传说组提示都上了悬浮层（F1-06）', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = {
      ...baseOverlayState({ memoryReaderEnabled: true, cloudStatsEnabled: true }),
      hs: {
        processRunning: true,
        scene: 'DRAFT',
        updateSourceConfigured: false,
        arenaDraftMode: 'REDRAFTING',
        arenaRedraft: REDRAFT,
        arenaOffer: {
          source: 'memory',
          statsMode: 'underground',
          statsContext: 'global',
          cards: [
            offerCard({
              cardId: 'LEG_A',
              name: '传说 A',
              packageAvg: 52.3,
              packageMin: 47,
              packageSize: 3,
              packageScored: 3,
            }),
            offerCard({ cardId: 'A_1', name: 'A1', isPackageCard: true, packageOf: 'LEG_A' }),
            offerCard({
              cardId: 'LEG_B',
              name: '传说 B',
              recommended: true,
              packageAvg: 57,
              packageMin: 56,
              packageSize: 3,
              packageScored: 3,
            }),
            offerCard({
              cardId: 'LEG_C',
              name: '传说 C',
              packageAvg: 54.5,
              packageMin: 54,
              packageSize: 3,
              packageScored: 2,
            }),
          ],
        },
      } as unknown as AppState['hs'],
    };
    const host = await bootOverlay(window, initial);
    try {
      /* ① 三选一舞台：每张父卡一格整组分，子卡不上舞台 */
      const widgets = [
        ...(document.querySelectorAll(
          '#arena-draft-options .arena-draft-card-widget',
        ) as unknown as HTMLElement[]),
      ];
      assert.equal(widgets.length, 3, '三张父卡');
      const groupCell = (w: HTMLElement): string =>
        w.querySelector('.arena-draft-package .value')?.textContent ?? '';
      assert.equal(
        widgets[0]!.querySelector('.arena-draft-package .label')?.textContent,
        ZH['arena.packageCellLabel'],
      );
      assert.equal(groupCell(widgets[0]!), '52.3 / 47.0');
      assert.equal(groupCell(widgets[1]!), '57.0 / 56.0');
      assert.equal(groupCell(widgets[2]!), '54.5 / 54.0 · 2/3', '只有部分组员有数据时写明');

      /* ② 重抽中：三选一下面多一行建议，只列标了的牌 */
      const line = document.querySelector('#arena-draft-options .arena-draft-redraft');
      assert.ok(line, '重抽中舞台缺「可考虑替换」一行');
      const text = line.textContent ?? '';
      assert.ok(text.includes('弱卡一 ×2') && text.includes('弱卡二'), text);
      assert.ok(!text.includes('强卡'), '没标的牌不进建议');
      assert.ok(text.includes('可考虑替换'), `措辞必须是建议：${text}`);

      /* ③ 改牌阶段（没有三选一）：舞台给重抽建议，不再挂「读不到候选」 */
      await host.push((s) => ({ ...s, hs: { ...s.hs, arenaOffer: undefined } }));
      assert.ok(document.querySelector('#arena-draft-options .arena-draft-redraft'));
      assert.equal(document.querySelector('#arena-draft-options .arena-draft-miss'), null);

      /* ④ 重抽参考没了（例如云统计关）：退回原因胶囊（F2-10 原行为） */
      await host.push((s) => ({ ...s, hs: { ...s.hs, arenaRedraft: undefined } }));
      assert.equal(document.querySelector('#arena-draft-options .arena-draft-redraft'), null);
      assert.ok(document.querySelector('#arena-draft-options .arena-draft-miss'));

      /* ⑤ 竞技场对局：对手打出了传说 A，面板列出同组还没见到的牌 */
      await host.push((s) => ({
        ...s,
        hs: { ...s.hs, scene: 'GAMEPLAY', arenaDraftMode: 'ACTIVE_DRAFT_DECK' },
        game: {
          inGame: true,
          turn: 5,
          myTurn: false,
          myThinkSec: 0,
          oppThinkSec: 0,
          gameType: 'GT_UNDERGROUND_ARENA',
        } as GameVM,
        opp: {
          ...s.opp,
          klass: 'MAGE',
          handSize: 4,
          deckCount: 20,
          played: [{ cardId: 'LEG_A', name: '传说 A', cost: 5, count: 1 }],
          arenaPackageHints: [
            {
              face: { cardId: 'LEG_A', name: '传说 A', cost: 5 },
              played: [{ cardId: 'LEG_A', name: '传说 A', cost: 5 }],
              rest: [
                { cardId: 'A_1', name: '配套一', cost: 1 },
                { cardId: 'A_2', name: '配套二', cost: 2 },
              ],
            },
          ],
        } as unknown as OppVM,
      }));
      const body = document.getElementById('opp-body') as unknown as HTMLElement;
      assert.ok(
        (body.textContent ?? '').includes(ZH['overlay.arenaPackageTitle']!),
        '缺「传说组 · 本机学习」分节',
      );
      const note = body.querySelector('.opp-package-note')?.textContent ?? '';
      assert.equal(note, ZH['overlay.arenaPackagePlayed']!.replace('{name}', '传说 A'));
      const rows = [
        ...(body.querySelectorAll('.row[data-opp-package]') as unknown as HTMLElement[]),
      ].map((el) => [
        el.querySelector('.name')?.textContent ?? '',
        el.querySelector('.cnt')?.textContent ?? '',
      ]);
      assert.deepEqual(rows, [
        ['配套一', ZH['overlay.arenaPackageRest']],
        ['配套二', ZH['overlay.arenaPackageRest']],
      ]);

      /* ⑥ 宿主撤掉提示（非竞技场 / 没命中）：分节随之消失（指纹里有这一项） */
      await host.push((s) => ({
        ...s,
        opp: { ...s.opp, arenaPackageHints: undefined } as unknown as OppVM,
      }));
      assert.equal(
        (document.getElementById('opp-body') as unknown as HTMLElement).querySelector(
          '.row[data-opp-package]',
        ),
        null,
      );
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
