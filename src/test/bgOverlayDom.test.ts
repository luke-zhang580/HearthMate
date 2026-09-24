/**
 * 悬浮层战棋主区的真 DOM 行为（docs/12 §4.4 / WP-D）。
 *
 * 断言的是「结构不变时只改数字、不整建」这条性能契约——它靠源码正则锁不住：
 * 要么金币变化翻了结构指纹（整建回潮），要么 patch 宿主找不到而静默什么都不做。
 * 这里在 happy-dom 里跑真 renderBgMain / patchBgMainValues，比对 DOM 节点身份。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element as DomElement, HTMLElement } from 'happy-dom';
import { importRenderer, withDom, type DomContext } from './fixtures/dom';

/** 与 overlay.html 同构的最小骨架：战棋面板 + 主区 + 随从池宿主 */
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
  'bg.gold': '金币 {n}',
  'bg.goldNext': '下回合 {n}',
  'bg.bloodGem': '血宝石 +{atk}/+{hp}',
  'bg.heroPicks': '英雄候选',
  'bg.heroPicksHint': '云端场均',
  'bg.heroPickNoData': '无云端数据',
  'cloud.avgPlace': '场均 {n}',
  'cloud.top4': '前四 {n}%',
  'meta.sampleN': '样本 {n}',
  'bg.hpCurve': '血线',
  'bg.oppMmr': '{name} {n}',
  'bg.oppMmrApprox': '疑似',
  'misc.withNote': '{text}（{note}）',
};

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: unknown): void;
}
interface MainModule {
  renderBgMain(bg: unknown): void;
  patchBgMainValues(bg: unknown): boolean;
}

function makeBg(over: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    heroes: [
      { heroCardId: 'TB_BaconShop_HERO_01', name: '我方英雄', health: 30, armor: 0, isMine: true },
      { heroCardId: 'TB_BaconShop_HERO_02', name: '对手英雄', health: 25, armor: 2 },
    ],
    gold: 3,
    hpCurve: [
      { turn: 1, mine: 40 },
      { turn: 3, mine: 34 },
    ],
    ...over,
  };
}

async function setup(
  ctx: DomContext,
  bg: Record<string, unknown>,
): Promise<{
  main: MainModule;
  setState: (next: Record<string, unknown>) => void;
}> {
  const context = await importRenderer<ContextModule>('shared/context.js');
  const state = await importRenderer<StateModule>('overlayBg/state.js');
  const main = await importRenderer<MainModule>('overlayBg/main.js');
  let current: Record<string, unknown> = {
    lang: 'zh-CN',
    i18n: I18N,
    settings: { showBgPanel: true },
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
  return { main, setState: (next) => (current = { ...current, bg: next }) };
}

test('悬浮层战棋主区：血线只变数字时原位 patch，不重建英雄行；金币已不在主区（§4.4 / D2-30 #4）', async () => {
  await withDom(SHELL, async (ctx) => {
    const bg = makeBg();
    const { main, setState } = await setup(ctx, bg);
    main.renderBgMain(bg);

    const body = ctx.byId('bg-main');
    const heroRowBefore = body.querySelector('.bg-hero-row');
    assert.ok(heroRowBefore, '前置：英雄行已渲染');
    // D2-30 #4：金币进头部 #bg-sub 胶囊（renderBgSub），主区不再有金币行
    assert.equal(body.querySelector('.bg-gold-row'), null, '主区仍有金币行');
    assert.ok(!(body.textContent ?? '').includes('金币 3'), '金币仍画在主区');
    assert.equal(
      body.querySelectorAll('.bg-hp-curve svg polyline.me').length,
      1,
      '前置：血线是一条我方折线',
    );

    const next = makeBg({ gold: 7, goldNext: 9, hpCurve: [{ turn: 1, mine: 40 }] });
    setState(next);
    assert.equal(main.patchBgMainValues(next), true, 'patch 必须成立');
    const points = body.querySelector('.bg-hp-curve svg polyline.me')?.getAttribute('points') ?? '';
    // 只剩一个点：画成贯穿画布的一小段横线（单点 polyline 不可见）
    assert.equal(points.trim().split(/\s+/).length, 2, `血线那一行按新数据重建：${points}`);
    assert.equal(
      body.querySelector('.bg-hero-row'),
      heroRowBefore,
      '英雄行必须是同一个节点——金币变一下整建英雄列表正是 §4.4 要修的问题',
    );
  });
});

test('悬浮层战棋主区：血线出现 / 消失属于结构变化，patch 拒绝并交回整建；金币有无与主区无关', async () => {
  await withDom(SHELL, async (ctx) => {
    const bg = makeBg();
    const { main } = await setup(ctx, bg);
    main.renderBgMain(bg);
    // 金币消失：D2-30 #4 起主区不画金币，patch 照常成立
    assert.equal(main.patchBgMainValues(makeBg({ gold: undefined })), true);
    // 血线消失：宿主还在但数据没了 → patch 不成立，调用方会整建
    assert.equal(main.patchBgMainValues(makeBg({ hpCurve: [] })), false);
  });
});

test('悬浮层战棋主区：选人阶段渲染候选表，缺云端数据时明写「无云端数据」', async () => {
  await withDom(SHELL, async (ctx) => {
    const bg = makeBg({
      heroPicks: [
        { heroCardId: 'H1', name: '甲', avgPlace: 4.12, top4Pct: 52.3, cloudN: 1200 },
        { heroCardId: 'H2', name: '乙' },
      ],
    });
    const { main } = await setup(ctx, bg);
    main.renderBgMain(bg);
    const rows = [...ctx.byId('bg-main').querySelectorAll('.bg-env-races')].filter(
      (el: DomElement) => !!(el as HTMLElement).dataset?.cardId,
    );
    assert.equal(rows.length, 2, '两个候选各一行');
    assert.match(rows[0]!.textContent ?? '', /甲/);
    assert.match(rows[0]!.textContent ?? '', /场均 4\.12/);
    assert.match(rows[0]!.textContent ?? '', /前四 52\.3%/);
    assert.match(rows[0]!.textContent ?? '', /样本 1200/);
    assert.match(rows[1]!.textContent ?? '', /无云端数据/, '缺数据要写明，不能留空让人以为是 0');
  });
});

test('D-5 / F2-11：「上次战斗」只剩阵容回看，旧宿主带来的 sim* 字段也不再画「? 暂不支持」', async () => {
  await withDom(SHELL, async (ctx) => {
    // 旧宿主（D-5 之前）恒带 simUnsupportedReason: 'unsupported'：新渲染层不再认这些字段
    const bg = makeBg({
      myCombatBoard: {
        turn: 5,
        cards: [{ cardId: 'BG_A', name: '随从甲', cost: 2, atk: 3, health: 4 }],
      },
      simUnsupportedReason: 'unsupported',
    });
    const { main } = await setup(ctx, bg);
    main.renderBgMain(bg);
    const body = ctx.byId('bg-main');
    const block = body.querySelector('.bg-combat-block');
    assert.ok(block, '前置：有我方战斗盘面时「上次战斗」区块照常出现');
    assert.equal(block!.querySelector('.bg-ratio'), null, '不再画虚线比例条');
    assert.equal(block!.querySelector('.bg-unsupported-why'), null, '不再画「暂不支持」原因行');
    assert.ok(!block!.textContent!.includes('bg.simUnsupported'), '不再引用模拟文案键');
    // 展开后只有阵容列
    (block!.querySelector('.bg-combat-head') as unknown as { click(): void }).click();
    main.renderBgMain(bg);
    const expanded = body.querySelector('.bg-combat-block')!;
    assert.ok(expanded.querySelector('.bg-combat-cols'), '展开后是双方阵容列');
    assert.ok(expanded.textContent!.includes('随从甲'));
    assert.ok(!expanded.textContent!.includes('bg.sim'), '展开后也没有任何模拟细节');
  });
});

test('IR-F-10：对手 MMR 行挂可折行的文本行类，不再被 .bg-chip 的 nowrap 硬裁；金币行已移出环境区（D2-30 #4）', async () => {
  await withDom(SHELL, async (ctx) => {
    const bg = makeBg({
      gold: 7,
      goldNext: 10,
      bloodGemAtk: 2,
      bloodGemHealth: 2,
      shop: [
        { cardId: 'BG_S1', name: '商店随从甲' },
        { cardId: 'BG_S2', name: '商店随从乙' },
      ],
      oppMmr: [
        { name: 'LongNicknamePlayer', rating: 6500, approx: true },
        { name: '另一个对手', rating: 7200 },
      ],
    });
    const { main } = await setup(ctx, bg);
    main.renderBgMain(bg);
    const env = ctx.document.querySelector('#bg-main .bg-env');
    assert.ok(env, '前置：环境区已渲染');
    assert.equal(env!.querySelector('.bg-gold-row'), null, '金币行应移到头部胶囊（D2-30 #4）');
    assert.ok(!(env!.textContent ?? '').includes('金币 7'), '环境区仍有金币');
    const mmr = [...env!.children].find((el) => (el.textContent ?? '').includes('6500'));
    assert.ok(mmr, '前置：对手 MMR 行已渲染');
    assert.ok(mmr!.classList.contains('bg-env-text'), '对手 MMR 行是纯文本，须可折行');
    // 金币变化不影响主区：数值 patch 照常成立
    assert.equal(main.patchBgMainValues(makeBg({ ...bg, gold: 8 })), true);
  });
});
