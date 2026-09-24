/**
 * 悬浮层 HUD 的行为测试（happy-dom）：计数徽章与持续物行。
 *
 * 锁的是 2026-09-22 审阅 WP-4b 的三条：
 *   · #12 疲劳徽章的危险色按**各自**牌库判断（此前两侧都读我方 deck.totalRemaining，
 *     我方牌库见底时对手那枚也跟着红）；
 *   · #15 counterSemantics 的 quest 分支是死代码（计数器表里没有 id 含 quest 的项），
 *     真正的任务进度在持续物行上，达成态要有出口；
 *   · #16 abyssalCurse 的 auto 接上 my/oppAbyssalSynergy（与其余 40 余项同一模式）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState } from '../shared/contract/index.js';

const ROOT = path.resolve(__dirname, '../..');
const ZH: Record<string, string> = JSON.parse(
  fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8'),
) as Record<string, string>;

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface HudModule {
  initOverlayHud(host: Record<string, unknown>): void;
  patchCounters(): { deck: boolean; opp: boolean };
  effectsSection(side: 'mine' | 'opp'): HTMLElement | null;
  updateTurnElapsed(): void;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}

/** COUNTER_SPECS 里按数组读的两个字段：缺了会在 value() 里当场抛 */
const ARRAY_COUNTERS = { mySpellSchools: [], oppSpellSchools: [], myTribes: [], oppTribes: [] };

/** 只填 visibleCounters / effectsSection 真正读到的字段 */
function makeState(
  over: { counters?: Record<string, unknown> } & Record<string, unknown>,
): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: { uiMode: 'expert', showCounters: true, showEffects: true, counterModes: {} },
    game: { inGame: true, gameType: 'GT_RANKED', myClass: 'MAGE' },
    opp: { klass: 'WARRIOR', handSize: 0, deckCount: 30 },
    deck: { totalRemaining: 30 },
    effects: null,
    ...over,
    counters: { ...ARRAY_COUNTERS, ...(over.counters ?? {}) },
  } as unknown as AppState;
}

const badgeOf = (host: HTMLElement, id: string): HTMLElement | null =>
  host.querySelector(`.counter-badge[data-counter="${id}"]`) as unknown as HTMLElement | null;

test('计数徽章：疲劳危险色按各自牌库判断，深渊诅咒接上协同门控', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { initOverlayHud, patchCounters } = await importRenderer<HudModule>('overlayHud.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayHud({
      soloPanel: null,
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      render: () => {},
      scheduleRender: () => {},
      makeKeyboardClickable: () => {},
      bindOverlayFold: () => {},
      overlayFold: {},
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      streamerMask: null,
      streamerMaskBg: null,
    });
    const deckHost = document.querySelector('#deck-counters') as unknown as HTMLElement;
    const oppHost = document.querySelector('#opp-counters') as unknown as HTMLElement;
    const render = (s: AppState): void => {
      state = s;
      patchCounters();
    };

    /* WP-4b #12：我方牌库只剩 2 张、对手还有 30 张。
       疲劳危险色的阈值是「本侧伤害 > 1 或本侧牌库 <= 3」，所以只有我方那枚该变红。
       两侧都设 always，才比得出「同一帧里两枚徽章上色不同」。 */
    const bothAlways = {
      uiMode: 'expert',
      showCounters: true,
      showEffects: true,
      counterModes: { fatigue: { mine: 'always', opp: 'always' } },
    };
    render(
      makeState({
        settings: bothAlways,
        deck: { totalRemaining: 2 },
        opp: { klass: 'WARRIOR', handSize: 0, deckCount: 30 },
        counters: { myFatigue: 0, oppFatigue: 0 },
      }),
    );
    const myFatigue = badgeOf(deckHost, 'fatigue');
    const oppFatigue = badgeOf(oppHost, 'fatigue');
    assert.ok(myFatigue, '缺我方疲劳徽章');
    assert.ok(oppFatigue, '缺对手疲劳徽章');
    assert.equal(myFatigue!.classList.contains('bad'), true, '我方牌库只剩 2 张，该是危险色');
    assert.equal(
      oppFatigue!.classList.contains('bad'),
      false,
      '对手还有 30 张牌，那枚徽章不该跟着我方牌库变红',
    );

    /* 反过来：对手牌库见底、我方满牌库 */
    render(
      makeState({
        settings: bothAlways,
        deck: { totalRemaining: 30 },
        opp: { klass: 'WARRIOR', handSize: 0, deckCount: 1 },
        counters: { myFatigue: 0, oppFatigue: 0 },
      }),
    );
    assert.equal(badgeOf(deckHost, 'fatigue')!.classList.contains('bad'), false);
    assert.equal(badgeOf(oppHost, 'fatigue')!.classList.contains('bad'), true);

    /* WP-4b #16：深渊诅咒——有标签但当前为 0，靠协同门控亮出来。
       缺标签（value 为 null）时整侧仍然隐藏，协同不会凭空造一个 0。 */
    render(
      makeState({
        counters: { myAbyssalCurse: 0, myAbyssalSynergy: true },
      }),
    );
    assert.ok(
      badgeOf(deckHost, 'abyssalCurse'),
      '卡组里有深渊诅咒相关卡时该自动显示（其余 40 余项卡牌计数都是这个模式）',
    );
    assert.equal(
      badgeOf(deckHost, 'abyssalCurse')!.querySelector('.counter-val')?.textContent,
      '0',
    );
    assert.equal(badgeOf(oppHost, 'abyssalCurse'), null, '对手没有标签也没有协同，不显示');
    render(makeState({ counters: { myAbyssalSynergy: true } }));
    assert.equal(
      badgeOf(deckHost, 'abyssalCurse'),
      null,
      '缺 TAG_SCRIPT_DATA_NUM_1 时整侧隐藏，协同不得凭空造一个 0',
    );
  });
});

test('持续物行：任务进度达成（progress >= total）有形状 + 色两条通道', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { initOverlayHud, effectsSection } = await importRenderer<HudModule>('overlayHud.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayHud({
      soloPanel: null,
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      render: () => {},
      scheduleRender: () => {},
      makeKeyboardClickable: () => {},
      bindOverlayFold: () => {},
      overlayFold: {},
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      streamerMask: null,
      streamerMaskBg: null,
    });

    state = makeState({
      effects: {
        mine: [
          { cardId: 'Q1', name: '进行中的任务', cost: 1, kind: 'quest', progress: 2, total: 5 },
          { cardId: 'Q2', name: '已达成的任务', cost: 1, kind: 'quest', progress: 5, total: 5 },
          { cardId: 'W1', name: '武器', cost: 3, kind: 'weapon', atk: 3, durability: 2 },
        ],
        opp: [],
      },
    });
    const sec = effectsSection('mine');
    assert.ok(sec, '该有持续物区块');
    const rows = [...(sec!.querySelectorAll('.row') as unknown as HTMLElement[])];
    assert.deepEqual(
      rows.map((r) => r.querySelector('.cnt')?.textContent),
      [
        ZH['overlay.questProgress']!.replace('{x}', '2').replace('{y}', '5'),
        ZH['overlay.questProgress']!.replace('{x}', '5').replace('{y}', '5'),
        '3/2',
      ],
    );
    // 进行中：没有达成态
    assert.equal(rows[0]!.getAttribute('data-quest-done'), null);
    assert.equal(rows[0]!.querySelector('.cnt')?.classList.contains('best'), false);
    // 达成：右端计数走 .cnt.best 的 ok 色 + i-ok-f（形状通道，不只靠颜色）
    assert.equal(rows[1]!.getAttribute('data-quest-done'), '1');
    assert.equal(rows[1]!.querySelector('.cnt')?.classList.contains('best'), true);
    assert.deepEqual(
      [...rows[1]!.querySelectorAll('.marks use')].map((u) => u.getAttribute('href')),
      ['#i-ok-f'],
    );
    // 武器行不受影响
    assert.equal(rows[2]!.getAttribute('data-quest-done'), null);

    // total 为 0（进度不可知）不算达成：0 >= 0 会把每一张没有总数的持续物都点亮
    state = makeState({
      effects: {
        mine: [{ cardId: 'Q3', name: '无总数', cost: 1, kind: 'quest', progress: 0, total: 0 }],
        opp: [],
      },
    });
    const sec2 = effectsSection('mine')!;
    assert.equal(sec2.querySelector('.row')?.getAttribute('data-quest-done'), null);
  });
});

test('计数徽章：B2-21 新机制（兆示 / 延系 / 拉法姆）按协同出现，字段缺省按 0 / 空读', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { initOverlayHud, patchCounters } = await importRenderer<HudModule>('overlayHud.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayHud({
      soloPanel: null,
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      render: () => {},
      scheduleRender: () => {},
      makeKeyboardClickable: () => {},
      bindOverlayFold: () => {},
      overlayFold: {},
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      streamerMask: null,
      streamerMaskBg: null,
    });
    const deckHost = document.querySelector('#deck-counters') as unknown as HTMLElement;
    const valueOf = (id: string): string | null | undefined =>
      badgeOf(deckHost, id)?.querySelector('.counter-val')?.textContent;

    // 没有协同、字段全缺省：auto 下三枚都不出
    state = makeState({});
    patchCounters();
    for (const id of ['herald', 'kindred', 'rafaam']) {
      assert.equal(badgeOf(deckHost, id), null, `${id} 无协同不该自动出现`);
    }

    // 卡组有协同：兆示层数、上一回合的种族 + 学派、已打出的拉法姆
    state = makeState({
      counters: {
        myHerald: 2,
        myHeraldSynergy: true,
        myKindredRaces: ['BEAST'],
        myKindredSchools: ['FIRE'],
        myKindredSynergy: true,
        myRafaam: 3,
        myRafaamSynergy: true,
      },
    });
    patchCounters();
    assert.equal(valueOf('herald'), '2');
    assert.equal(valueOf('kindred'), `${ZH['race.BEAST']} ${ZH['school.FIRE']}`);
    assert.equal(valueOf('rafaam'), '3/9');

    // Always 模式下字段缺省：显示 0，不抛
    state = makeState({
      settings: {
        uiMode: 'expert',
        showCounters: true,
        showEffects: true,
        counterModes: {
          herald: { mine: 'always', opp: 'auto' },
          kindred: { mine: 'always', opp: 'auto' },
          rafaam: { mine: 'always', opp: 'auto' },
        },
      },
    });
    patchCounters();
    assert.equal(valueOf('herald'), '0');
    assert.equal(valueOf('kindred'), '0');
    assert.equal(valueOf('rafaam'), '0/9');
  });
});

test('IR2-H-17 / R7-X2：回合秒表每跳一秒只改文字节点，不产生会触发矩形整表重采的 DOM 记录', async () => {
  // 回合行在运行期由卡组面板建出，这里补一个最小结构：命中元素 .panel 里的时钟 + 预算条
  const extra =
    '<div class="panel" id="h17-panel"><div class="panel-turn"><span id="turn-elapsed"></span>' +
    '<span class="turn-track"><span id="turn-progress"></span></span></div></div>';
  await withDom(hostBodyHtml('overlay') + extra, async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { updateTurnElapsed } = await importRenderer<HudModule>('overlayHud.js');
    const t0 = 1_790_000_000_000;
    let now = t0 + 3_000;
    const realNow = Date.now;
    Date.now = () => now;
    try {
      const state = makeState({
        game: { inGame: true, gameType: 'GT_RANKED', matchStartedAt: t0, turnStartedAt: t0 },
      });
      initSharedState(() => state);
      updateTurnElapsed();
      const el = document.getElementById('turn-elapsed') as unknown as HTMLElement;
      assert.match(el.textContent ?? '', /0:03/);
      // 与 tauri/api.ts 矩形上报的 MutationObserver 同一组观察项；style 写入另由 styleMovesRects 判
      //（计时条在命中元素内部，不触发），这里只数其余会直接触发重采的记录
      const triggering: string[] = [];
      const mo = new window.MutationObserver((records) => {
        for (const r of records) {
          if (r.type !== 'attributes' || r.attributeName !== 'style') {
            triggering.push(`${r.type}:${r.attributeName ?? ''}`);
          }
        }
      });
      mo.observe(document.documentElement, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ['class', 'style', 'hidden', 'data-locked'],
      });
      for (let i = 1; i <= 10; i += 1) {
        now += 1_000;
        updateTurnElapsed();
        await Promise.resolve();
      }
      await new Promise((r) => setTimeout(r, 0));
      mo.disconnect();
      assert.deepEqual(triggering, [], '秒表跳秒产生了会触发整表重采的 DOM 记录');
      assert.match(el.textContent ?? '', /0:13/, '文字没跟着走');
    } finally {
      Date.now = realNow;
    }
  });
});
