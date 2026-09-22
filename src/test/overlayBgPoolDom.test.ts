/**
 * 悬浮层战棋随从池的种族筛选（CR-20）。
 *
 * 筛选状态是模块级变量、跨局不重置：上一局点了「鱼人」，新局鱼人轮空时整池空白、
 * 也没有任何 chip 高亮。选中的种族不在本局池里时必须回落到「全部」。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element as DomElement, HTMLElement } from 'happy-dom';
import { importRenderer, withDom, type DomContext } from './fixtures/dom';

const SHELL = `<div id="bg-pool-host"></div>`;

const I18N: Record<string, string> = {
  'overlay.bgPool': '随从池',
  'overlay.bgPoolBasis': '我方占用口径',
  'overlay.bgPoolLeft': '余 {n}',
  'race.ALL': '全部',
  'bg.tier': '{n} 本',
};

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: unknown): void;
}
interface PoolModule {
  renderBgPoolIfChanged(): boolean;
}

function pool(races: string[]): Record<string, unknown> {
  return {
    tiers: [
      {
        tier: 1,
        minions: races.map((race, i) => ({
          cardId: `BG_${race}_${i}`,
          name: `${race}${i}`,
          races: [race],
          remaining: 15,
        })),
      },
    ],
  };
}

async function setup(ctx: DomContext): Promise<{
  mod: PoolModule;
  setPool: (next: Record<string, unknown>) => void;
}> {
  const context = await importRenderer<ContextModule>('shared/context.js');
  const state = await importRenderer<StateModule>('overlayBg/state.js');
  const mod = await importRenderer<PoolModule>('overlayBg/pool.js');
  let current: Record<string, unknown> = { lang: 'zh-CN', i18n: I18N, bgPool: pool(['MURLOC']) };
  context.initSharedState(() => current);
  state.setHost({
    soloPanel: null,
    bgPanel: null,
    $: (sel: string) => ctx.document.querySelector(sel),
    mkRow: (opts: { name: string }) => {
      const row = ctx.document.createElement('div');
      row.className = 'row';
      row.textContent = opts.name;
      return row;
    },
    render: () => undefined,
    makeKeyboardClickable: () => undefined,
    tEnum: (_prefix: string, raw?: string) => raw ?? '',
    api: {},
  });
  return { mod, setPool: (next) => (current = { ...current, bgPool: next }) };
}

function chips(ctx: DomContext): HTMLElement[] {
  return [...ctx.document.querySelectorAll('.bg-pool-chip')] as unknown as HTMLElement[];
}

function click(el: DomElement | HTMLElement): void {
  (el as HTMLElement).click();
}

test('CR-20：上局选中的种族在新局轮空时回落「全部」，池不空白且「全部」高亮', async () => {
  await withDom(SHELL, async (ctx) => {
    const { mod, setPool } = await setup(ctx);
    mod.renderBgPoolIfChanged();
    // 展开区块
    click(ctx.query('.bg-pool-head'));
    mod.renderBgPoolIfChanged();
    const murloc = chips(ctx).find((c) => c.textContent === 'MURLOC');
    assert.ok(murloc, '前置：本局有鱼人 chip');
    click(murloc!);
    mod.renderBgPoolIfChanged();
    assert.ok(
      chips(ctx)
        .find((c) => c.textContent === 'MURLOC')!
        .className.includes('active'),
      '前置：鱼人被选中',
    );

    // 新局：鱼人轮空
    setPool(pool(['BEAST', 'DEMON']));
    mod.renderBgPoolIfChanged();
    const active = chips(ctx).filter((c) => c.className.includes('active'));
    assert.deepEqual(
      active.map((c) => c.textContent),
      ['全部'],
      '回落到「全部」且只有它高亮',
    );
    assert.equal(
      ctx.document.querySelectorAll('.bg-pool-tier').length,
      1,
      '池不空白：本局的等级档照常列出',
    );
  });
});

test('CR-20 对照：选中的种族本局仍在时保持筛选', async () => {
  await withDom(SHELL, async (ctx) => {
    const { mod, setPool } = await setup(ctx);
    setPool(pool(['MURLOC', 'BEAST']));
    mod.renderBgPoolIfChanged();
    if (!ctx.document.querySelector('.bg-pool-chip')) {
      click(ctx.query('.bg-pool-head'));
      mod.renderBgPoolIfChanged();
    }
    click(chips(ctx).find((c) => c.textContent === 'BEAST')!);
    mod.renderBgPoolIfChanged();
    setPool(pool(['BEAST', 'DEMON']));
    mod.renderBgPoolIfChanged();
    const active = chips(ctx).filter((c) => c.className.includes('active'));
    assert.deepEqual(
      active.map((c) => c.textContent),
      ['BEAST'],
    );
  });
});
