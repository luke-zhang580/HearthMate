/**
 * 悬停弹层的「纯池子锚点」（happy-dom）。
 *
 * 2026-09-22 审阅 #4：`bindHoverContainer` 的三处命中都写死 `closest('[data-card-id]')`，
 * 于是身份未知的行（对手手牌逐张、贴屏手牌标记的未知胶囊）**根本进不了弹层**——
 * 它们刻意不设 data-card-id（没有身份可言），但 `data-possible-json` 里躺着一整个
 * 「可能的牌」池，建好了却没有出口。
 *
 * 修法：锚点选择器放宽成 `[data-card-id],[data-possible-pool]`，`show()` 对没有 cardId
 * 的锚点走纯池子分支（不发 get-card-detail，空 id 请求必然落空）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { importRenderer, withDom } from './fixtures/dom';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface CardPopModule {
  createCardPop(cfg: Record<string, unknown>): {
    bindHoverContainer(el: HTMLElement): void;
    activeCardId(): string | null;
    isPinned(): boolean;
  };
  CARD_POP_ANCHOR_SEL: string;
  POOL_ONLY_CARD_ID: string;
}

const POOL = [
  { cardId: 'P1', name: '爪牙甲', cost: 1 },
  { cardId: 'P2', name: '爪牙乙', cost: 1 },
];

const HTML = `
<div id="host">
  <div class="row unknown" data-possible-pool="1" data-possible-json='${JSON.stringify(POOL)}'>
    <div class="name"><span>身份未知</span></div>
  </div>
  <div class="row" data-card-id="EX1_277"><div class="name"><span>奥术飞弹</span></div></div>
</div>
<div id="card-pop" class="hidden"></div>`;

test('纯池子锚点：没有 cardId 也能出弹层，且不发 get-card-detail', async () => {
  await withDom(HTML, async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    initSharedState(() => ({ lang: 'zh-CN', i18n: {} }));
    const mod = await importRenderer<CardPopModule>('shared/cardPop.js');

    /* 命中选择器必须同时认两种锚点：没有它，未知行连 mouseover 都不会被接住 */
    assert.equal(mod.CARD_POP_ANCHOR_SEL, '[data-card-id],[data-possible-pool]');

    const detailCalls: string[] = [];
    const pop = document.getElementById('card-pop') as unknown as HTMLElement;
    const ctl = mod.createCardPop({
      pop,
      popSelector: '#card-pop',
      position: () => {},
      findAnchor: () => null,
      getCardDetails: (cardId: string) => {
        detailCalls.push(cardId);
        return Promise.resolve({
          related: [],
          parents: [],
          card: { cardId, name: '奥术飞弹', cost: 1 },
        });
      },
      hideWhenDetailAnchorLost: false,
      possiblePool: true,
      genPoolSearch: false,
      clickToPin: true,
      mouseCtrlPin: false,
    });
    const host = document.getElementById('host') as unknown as HTMLElement;
    ctl.bindHoverContainer(host);

    const unknownRow = host.querySelector('.row.unknown') as unknown as HTMLElement;
    const knownRow = host.querySelector('.row[data-card-id]') as unknown as HTMLElement;

    /* ① 未知行：祖先链上能被命中（CSS 的 pointer-events 之外还要这一层） */
    assert.ok(unknownRow.closest(mod.CARD_POP_ANCHOR_SEL), '未知行进不了锚点选择器');

    /* ② 点击未知行：弹层展开、铺出整池，且一次详情请求都没发 */
    unknownRow.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(pop.classList.contains('hidden'), false, '纯池子锚点该能唤出弹层');
    assert.deepEqual(detailCalls, [], '没有身份可查，不得拿空 id 去发 get-card-detail');
    const cells = [...(pop.querySelectorAll('.pop-rel-card') as unknown as HTMLElement[])];
    assert.deepEqual(
      cells.map((c) => c.getAttribute('data-card-id')),
      ['P1', 'P2'],
      '池子里两张候选都要铺出来',
    );
    assert.equal(ctl.activeCardId(), mod.POOL_ONLY_CARD_ID, '纯池子锚点用哨兵身份占位');
    assert.equal(ctl.isPinned(), true, 'clickToPin 对纯池子锚点同样生效');

    /* ③ 再点一次同一行 = 收起（与带 cardId 的行同一套开关语义） */
    unknownRow.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await Promise.resolve();
    assert.equal(pop.classList.contains('hidden'), true);
    assert.equal(ctl.activeCardId(), null);

    /* ④ 带 cardId 的行不受影响：照常请求详情 */
    knownRow.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(detailCalls, ['EX1_277']);
    assert.equal(ctl.activeCardId(), 'EX1_277');
  });
});

test('纯池子锚点：池子为空时不留一个空壳弹层', async () => {
  await withDom(
    `<div id="host"><div class="row unknown" data-possible-pool="1"></div></div>
     <div id="card-pop" class="hidden"></div>`,
    async ({ document, window }) => {
      const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
      initSharedState(() => ({ lang: 'zh-CN', i18n: {} }));
      const mod = await importRenderer<CardPopModule>('shared/cardPop.js');
      const pop = document.getElementById('card-pop') as unknown as HTMLElement;
      const ctl = mod.createCardPop({
        pop,
        popSelector: '#card-pop',
        position: () => {},
        findAnchor: () => null,
        getCardDetails: () => Promise.reject(new Error('不该被调用')),
        hideWhenDetailAnchorLost: false,
        possiblePool: true,
        genPoolSearch: false,
        clickToPin: true,
        mouseCtrlPin: false,
      });
      const host = document.getElementById('host') as unknown as HTMLElement;
      ctl.bindHoverContainer(host);
      (host.querySelector('.row') as unknown as HTMLElement).dispatchEvent(
        new window.MouseEvent('click', { bubbles: true }),
      );
      await Promise.resolve();
      assert.equal(pop.classList.contains('hidden'), true, '标了 possiblePool 却没给池子：收起');
      assert.equal(ctl.activeCardId(), null);
    },
  );
});
