/**
 * WP-4C（F1-07）：战棋饰品 / 黑暗赠礼选择时刻的候选统计。
 *
 * 两路数据都要如实：云端（Firestone，云统计开关下；黑暗赠礼没有公开统计）写来源与样本，
 * 缺数据写「无云端数据」，云统计关了写「已关闭」；本机统计样本不足时只报次数、标「样本不足」，
 * 不拿一两局算出来的场均冒充结论。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element as DomElement } from 'happy-dom';
import { importRenderer, withDom, type DomContext } from './fixtures/dom';
import {
  BG_OFFER_CLOUD_MIN_N,
  BG_OFFER_MIN_PICKS,
  bgOfferCloudView,
  bgOfferMineView,
} from '../shared/overlay.js';

const SHELL = `
<div id="bg-panel">
  <div id="bg-title"></div>
  <div id="bg-sub"></div>
  <div id="bg-body">
    <div id="bg-main"></div>
    <div id="bg-pool-host"></div>
  </div>
</div>`;

const I18N: Record<string, string> = {
  'overlay.bgTitle': '酒馆战棋',
  'bg.heroPickNoData': '无云端数据',
  'cloud.avgPlace': '场均 {n}',
  'meta.sampleN': '样本 {n}',
  'bg.offer.trinket': '饰品选择',
  'bg.offer.darkGift': '黑暗赠礼',
  'bg.offer.hint': '来源 {mmr} {time}',
  'bg.offer.hintCloudOff': '云统计已关闭：只看本机',
  'bg.offer.pickRate': '选取 {n}%',
  'bg.offer.picks': '选 {picked}/{offered}',
  'bg.offer.mine': '本机',
  'bg.offer.mineNone': '本机无记录',
  'bg.offer.lowSample': '样本不足',
  'bg.offer.cloudOff': '云统计已关闭',
  'bg.offer.giftUnknown': '礼品未识别',
};

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: unknown): void;
}
interface MainModule {
  renderBgMain(bg: unknown): void;
}

function bgWithOffer(offer: Record<string, unknown>): Record<string, unknown> {
  return {
    heroes: [{ heroCardId: 'TB_BaconShop_HERO_01', name: '我方英雄', health: 30, armor: 0 }],
    offer,
  };
}

async function render(
  ctx: DomContext,
  bg: Record<string, unknown>,
  settings: Record<string, unknown> = {},
): Promise<DomElement[]> {
  const context = await importRenderer<ContextModule>('shared/context.js');
  const state = await importRenderer<StateModule>('overlayBg/state.js');
  const main = await importRenderer<MainModule>('overlayBg/main.js');
  const current = {
    lang: 'zh-CN',
    i18n: I18N,
    settings: { showBgPanel: true, cloudStatsEnabled: true, ...settings },
    bg,
  };
  context.initSharedState(() => current);
  state.setHost({
    soloPanel: null,
    bgPanel: ctx.byId('bg-panel'),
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
  main.renderBgMain(bg);
  return [...ctx.byId('bg-main').querySelectorAll('.bg-offer-row')];
}

const text = (row: DomElement, sel: string): string => row.querySelector(sel)?.textContent ?? '';

test('F1-07：饰品候选同时列 Firestone 与本机统计；缺数据如实写，本机样本不足只报次数', async () => {
  await withDom(SHELL, async (ctx) => {
    const rows = await render(
      ctx,
      bgWithOffer({
        kind: 'trinket',
        candidates: [
          {
            cardId: 'T_A',
            name: '多彩罗盘',
            statId: 'T_A',
            cloudAvgPlace: 3.7696,
            cloudPickPct: 33.61,
            cloudN: 37860,
            myOffered: 6,
            myPicked: 4,
            myAvgPlace: 3.25,
          },
          { cardId: 'T_B', name: '冷门饰品', statId: 'T_B', myOffered: 2, myPicked: 1 },
          { cardId: 'T_C', name: '没见过', statId: 'T_C' },
        ],
      }),
    );
    assert.equal(rows.length, 3, '每个候选一行');
    const head = ctx.byId('bg-main').querySelector('.bg-offer .sep');
    assert.equal(head?.textContent, '饰品选择');
    assert.equal(head?.getAttribute('data-tip'), '来源 mmr-100 last-patch', '缺省切片写进来源提示');

    assert.equal(text(rows[0]!, '.bg-offer-name'), '多彩罗盘');
    assert.equal(
      text(rows[0]!, '.bg-offer-cloud'),
      'Firestone · 场均 3.77 · 选取 34% · 样本 37860',
    );
    assert.equal(text(rows[0]!, '.bg-offer-mine'), '本机 · 场均 3.25 · 选取 67% · 选 4/6');

    assert.equal(text(rows[1]!, '.bg-offer-cloud'), '无云端数据', '云端没有就写明，不留空');
    assert.equal(text(rows[1]!, '.bg-offer-mine'), '本机 · 选 1/2 · 样本不足');
    assert.ok(rows[1]!.querySelector('.bg-offer-mine')!.className.includes('low'));

    assert.equal(text(rows[2]!, '.bg-offer-mine'), '本机无记录');
  });
});

test('F1-07：云统计关闭时云端一栏写「已关闭」，标题提示换成只看本机', async () => {
  await withDom(SHELL, async (ctx) => {
    const rows = await render(
      ctx,
      bgWithOffer({
        kind: 'trinket',
        candidates: [{ cardId: 'T_A', name: '甲', statId: 'T_A' }],
      }),
      { cloudStatsEnabled: false },
    );
    assert.equal(text(rows[0]!, '.bg-offer-cloud'), '云统计已关闭');
    const head = ctx.byId('bg-main').querySelector('.bg-offer .sep');
    assert.equal(head?.getAttribute('data-tip'), '云统计已关闭：只看本机');
  });
});

test('F1-07：黑暗赠礼候选带礼品名（认不出写「礼品未识别」），没有选择窗口时不出块', async () => {
  await withDom(SHELL, async (ctx) => {
    const rows = await render(
      ctx,
      bgWithOffer({
        kind: 'darkGift',
        candidates: [
          { cardId: 'M1', name: '随从甲', statId: 'G1', giftName: '镀金' },
          { cardId: 'M2', name: '随从乙' },
        ],
      }),
    );
    assert.equal(ctx.byId('bg-main').querySelector('.bg-offer .sep')?.textContent, '黑暗赠礼');
    assert.equal(text(rows[0]!, '.bg-offer-name'), '随从甲 · 镀金');
    assert.equal(text(rows[1]!, '.bg-offer-name'), '随从乙 · 礼品未识别');
    assert.equal(text(rows[0]!, '.bg-offer-cloud'), '无云端数据', '黑暗赠礼没有公开统计');
  });
  await withDom(SHELL, async (ctx) => {
    const rows = await render(ctx, {
      heroes: [{ heroCardId: 'H', name: '英雄', health: 30, armor: 0 }],
    });
    assert.equal(rows.length, 0);
    assert.equal(ctx.byId('bg-main').querySelector('.bg-offer'), null);
  });
});

test('F1-07 纯函数：本机统计选够 3 次才给场均 / 选取率；云端样本少标出来但照常显示', () => {
  assert.equal(BG_OFFER_MIN_PICKS, 3);
  assert.deepEqual(bgOfferMineView({}), { state: 'none' });
  assert.deepEqual(bgOfferMineView({ myOffered: 0, myPicked: 0 }), { state: 'none' });
  assert.deepEqual(bgOfferMineView({ myOffered: 5, myPicked: 2, myAvgPlace: 1 }), {
    state: 'low',
    picked: 2,
    offered: 5,
  });
  assert.deepEqual(bgOfferMineView({ myOffered: 4, myPicked: 3, myAvgPlace: 2.3333 }), {
    state: 'ok',
    avg: '2.33',
    pick: '75',
    picked: 3,
    offered: 4,
  });
  // 选中次数比出现次数多（手改过的战绩）按选中次数封顶，选取率不超过 100%
  assert.deepEqual(bgOfferMineView({ myOffered: 2, myPicked: 3 }), {
    state: 'ok',
    pick: '100',
    picked: 3,
    offered: 3,
  });

  assert.deepEqual(bgOfferCloudView({ cloudAvgPlace: 3 }, false), { state: 'off' });
  assert.deepEqual(bgOfferCloudView({}, true), { state: 'none' });
  assert.deepEqual(bgOfferCloudView({ cloudAvgPlace: Number.NaN }, true), { state: 'none' });
  assert.deepEqual(bgOfferCloudView({ cloudAvgPlace: 4, cloudN: BG_OFFER_CLOUD_MIN_N - 1 }, true), {
    state: 'ok',
    avg: '4.00',
    n: BG_OFFER_CLOUD_MIN_N - 1,
    low: true,
  });
  assert.deepEqual(
    bgOfferCloudView({ cloudAvgPlace: 3.456, cloudPickPct: 12.4, cloudN: 5000 }, true),
    { state: 'ok', avg: '3.46', pick: '12', n: 5000, low: false },
  );
});
