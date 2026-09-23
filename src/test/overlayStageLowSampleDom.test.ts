/**
 * 三选一 / 留牌舞台的「样本少」（D1-13 = D2-25）：起真入口，推一段选秀、再推一段调度。
 *
 * 规范 §4.2「数值不变灰、不降透明」、§6.12「格右上 ○ + 样本少、样本写进格子、舞台下方
 * `.arena-draft-note`」。旧实现：舞台格只有 `opacity:.78`（整块变灰），样本量与来源在舞台上
 * 无出口（setTip 挂在 pointer-events:none 的舞台上永远看不见），影响值只靠红绿区分，
 * `.arena-draft-note` 有 CSS 无产出，CSS 里还有一句写死中文的死规则。
 * 透明度 / 死规则属样式，由 overlayUiLocks.test 锁；这里锁 DOM 产出。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, ArenaOfferCard, DeckVM, GameVM } from '../shared/contract/index.js';

const ZH = zhDict();
const sampleText = (n: string): string => ZH['meta.sampleN']!.replace('{n}', n);

function offerCard(over: Partial<ArenaOfferCard>): ArenaOfferCard {
  return { cardId: 'X', name: 'X', cost: 1, ...over } as ArenaOfferCard;
}

test('舞台低样本：○ + 样本少 + 样本量写进格子，影响值带 ▲▼，舞台下方出来源注记', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = {
      ...baseOverlayState({ memoryReaderEnabled: true, cloudStatsEnabled: true }),
      hs: {
        processRunning: true,
        scene: 'DRAFT',
        updateSourceConfigured: false,
        arenaOffer: {
          source: 'memory',
          statsMode: 'normal',
          statsContext: 'global',
          cards: [
            offerCard({
              cardId: 'CS2_029',
              name: '火球术',
              n: 2400,
              drawnImpact: 1.2,
              deckImpact: 0.8,
              pickRate: 71,
              recommended: true,
            }),
            offerCard({
              cardId: 'CS2_033',
              name: '水元素',
              n: 1800,
              drawnImpact: -0.4,
              deckImpact: 0,
            }),
            offerCard({
              cardId: 'LOOT_062',
              name: '狗头人地卜师',
              n: 37,
              drawnImpact: 0.3,
              lowData: true,
            }),
          ],
        },
      } as unknown as AppState['hs'],
    };
    const host = await bootOverlay(window, initial);
    try {
      const widgets = [
        ...(document.querySelectorAll(
          '#arena-draft-options .arena-draft-card-widget',
        ) as unknown as HTMLElement[]),
      ];
      assert.equal(widgets.length, 3, '三选一舞台没出来');
      const low = widgets[2]!;
      assert.ok(low.classList.contains('arena-offer-low-data'));
      const head = low.querySelector('.arena-draft-card-head');
      assert.ok(head, '低样本格没有头行（○ + 样本少 + 样本量）');
      assert.ok(head.querySelector('.shape.sample'), '缺 ○ 形状通道（不能只靠透明度）');
      assert.ok((head.textContent ?? '').includes(ZH['state.lowSample']!));
      assert.ok(
        (head.textContent ?? '').includes(sampleText('37')),
        `样本量没写进格子：${head.textContent}`,
      );
      // 其余格同样有头行（行高一致），大样本压缩成 2.4k，且不挂「样本少」
      const first = widgets[0]!.querySelector('.arena-draft-card-head');
      assert.ok((first?.textContent ?? '').includes(sampleText('2.4k')), first?.textContent ?? '');
      assert.equal(first?.querySelector('.shape.sample'), null);
      // 影响值形状通道：正 ▲ 负 ▼，零不挂
      const shapesOf = (w: HTMLElement): string[] =>
        [
          ...(w.querySelectorAll('.arena-draft-stat .value .shape') as unknown as HTMLElement[]),
        ].map((el) =>
          el.classList.contains('good') ? 'good' : el.classList.contains('bad') ? 'bad' : '?',
        );
      assert.deepEqual(shapesOf(widgets[0]!), ['good', 'good']);
      assert.deepEqual(shapesOf(widgets[1]!), ['bad']);
      // 舞台下方注记：统计模式 + 样本口径
      const note = document.querySelector('#arena-draft-stage .arena-draft-note');
      assert.ok(note, '舞台下方没有 .arena-draft-note');
      assert.ok(
        (note.textContent ?? '').includes(ZH['arena.mode.normal']!),
        note.textContent ?? '',
      );
      assert.ok((note.textContent ?? '').includes(ZH['arena.statsGlobal']!));

      // 进一局、调度期：一张有数据但样本不可信、一张无数据、一张可信
      const game = {
        inGame: true,
        turn: 1,
        myTurn: false,
        myThinkSec: 0,
        oppThinkSec: 0,
        duringMulligan: true,
      } as GameVM;
      await host.push((s) => ({
        ...s,
        hs: { ...s.hs, scene: 'GAMEPLAY', arenaOffer: undefined },
        game,
        deck: {
          name: '冰法',
          source: 'manual',
          unknownCount: 0,
          sideboards: [],
          createdCards: [],
          cards: [],
          totalRemaining: 30,
          handSize: 3,
          topKnown: [],
          bottomKnown: [],
          mulliganHand: [
            { cardId: 'CS2_029', name: '火球术', cost: 4, pos: 1 },
            { cardId: 'CS2_033', name: '水元素', cost: 4, pos: 2 },
            { cardId: 'LOOT_062', name: '狗头人地卜师', cost: 2, pos: 3 },
          ],
        } as unknown as DeckVM,
        metaStats: {
          CS2_029: { mullKeep: 70, mullWr: 55, mullKeepN: 5200, mullKeepReliable: true },
          CS2_033: { mullKeep: 60, mullWr: 51, mullKeepN: 12, mullKeepReliable: false },
        },
        metaStatsSources: { CS2_029: { mullKeep: 'local' }, CS2_033: { mullKeep: 'local' } },
      }));
      const mull = [
        ...(document.querySelectorAll(
          '#mulligan-options .mulligan-card-widget',
        ) as unknown as HTMLElement[]),
      ];
      assert.equal(mull.length, 3, '留牌舞台没出来');
      const [trusted, lowSample, noData] = mull as [HTMLElement, HTMLElement, HTMLElement];
      assert.ok(
        lowSample.querySelector('.mulligan-card-badge .shape.sample'),
        '样本不足的徽章缺 ○',
      );
      assert.ok(
        (lowSample.querySelector('.mulligan-card-head')?.textContent ?? '').includes(
          sampleText('12'),
        ),
        '留牌格没写样本量',
      );
      assert.equal(trusted.querySelector('.mulligan-card-badge .shape.sample'), null);
      assert.ok(
        (trusted.querySelector('.mulligan-card-head')?.textContent ?? '').includes(
          sampleText('5.2k'),
        ),
      );
      // 无数据不是「样本少」：徽章仍是「无数据」，不挂 ○
      assert.equal(noData.querySelector('.mulligan-card-badge .shape.sample'), null);
      assert.equal(
        noData.querySelector('.mulligan-card-badge')?.textContent,
        ZH['overlay.mullNoData'],
      );
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
