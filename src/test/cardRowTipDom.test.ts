/**
 * 卡牌行卡名 tooltip 只在名字真被截断时才出（D2-28）。
 *
 * 旧行为：`buildCardRow` 给每个卡名都挂 `data-tip`（+ 原生 title），悬停一行时卡名 tip 与
 * 卡牌大图同时弹出，信息重复，tip 还盖住相邻行（主窗卡组页、悬浮层卡组 / 对手面板）。
 * 现在卡名挂 `data-tip-overflow`：ui/tip.ts 在显示前量一次，没截断就不出自绘 tip，
 * 同时把原生 title 暂时摘掉，不让系统气泡顶上来。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

interface TipModule {
  installTips(): void;
  hideTip(): void;
  showTipAtPoint(x: number, y: number): boolean;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}

test('卡名 tip：没截断不出（原生 title 也暂摘），截断了才出完整卡名', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const tip = await importRenderer<TipModule>('ui/tip.js', { fresh: true });
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    tip.installTips();
    const host = document.querySelector('#hm-tip') as unknown as HTMLElement;

    const row = buildCardRow(
      { rowClass: 'row', premiumNameTitle: (n: string, q: string) => `${n}（${q}）` },
      { cost: 4, name: '炎术士弗林·烈焰吞噬者', right: '×2', cardId: 'CS2_029' },
    );
    document.body.append(row as never);
    const name = row.querySelector('.name') as HTMLElement;
    assert.equal(name.getAttribute('data-tip'), '炎术士弗林·烈焰吞噬者', '卡名 tip 内容仍在');
    assert.ok(name.hasAttribute('data-tip-overflow'), '卡名 tip 应标成「截断才出」');

    const win = window as unknown as { document: { elementFromPoint: () => unknown } };
    win.document.elementFromPoint = (): unknown => name;
    let scroll = 120;
    let client = 120;
    Object.defineProperty(name, 'scrollWidth', { configurable: true, get: () => scroll });
    Object.defineProperty(name, 'clientWidth', { configurable: true, get: () => client });

    // ① 放得下：卡图大图会给出全名，这里不再叠一个 tip，也不让原生气泡顶上来
    tip.showTipAtPoint(10, 10);
    assert.equal(host.hidden, true, '卡名没截断却弹了 tip（与卡牌大图重复）');
    assert.equal(name.getAttribute('title'), null, '悬停期间原生 title 要暂时摘掉');
    tip.hideTip();
    assert.equal(name.getAttribute('title'), '炎术士弗林·烈焰吞噬者', '移开后原生 title 装回去');

    // ② 被省略号截断：tip 给出完整卡名
    client = 80;
    tip.showTipAtPoint(11, 11);
    assert.equal(host.hidden, false, '卡名被截断时应出 tip');
    assert.ok((host.textContent ?? '').includes('炎术士弗林·烈焰吞噬者'));
    tip.hideTip();

    // 其它 tip 不受影响：没有 data-tip-overflow 的节点照常出
    const plain = document.createElement('span');
    plain.setAttribute('data-tip', '说明');
    document.body.append(plain as never);
    win.document.elementFromPoint = (): unknown => plain;
    scroll = 0;
    client = 0;
    tip.showTipAtPoint(12, 12);
    assert.equal(host.hidden, false);
  });
});
