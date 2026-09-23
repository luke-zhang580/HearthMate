/**
 * 我方卡组面板的行为测试（happy-dom）：在真 overlay.html 的 `<body>` 里跑真 renderDeckPanel。
 *
 * 锁的是 docs/12 §4.2 两条「README 承诺过但代码里没有」的表现：
 *   · 已抽走的牌灰显（设置 `overlayShowDrawn`，默认开）——此前 remaining=0 整行隐藏，
 *     玩家看不到「我已经抽过什么」，列表长度还随抽牌抖动，`depleted` 分支成了死代码；
 *   · 下一抽概率列（`.pct`）——此前 `deckRowPct` 恒返回空串，每行仍占着 34px 空槽。
 *
 * 同 overlayOppDom：只开一次窗口（deck.ts 顶层就建了 IntersectionObserver，绑死在首次
 * import 的窗口上），窗口内按场景多次渲染，每次前 invalidateOverlayFps 作废指纹。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, CardVM } from '../shared/contract/index.js';

const ROOT = path.resolve(__dirname, '../..');
const ZH: Record<string, string> = JSON.parse(
  fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8'),
) as Record<string, string>;

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface StateModule {
  initOverlayConstructed(host: Record<string, unknown>): void;
  invalidateOverlayFps(keys?: readonly string[]): string[];
}
interface DeckModule {
  renderDeckPanel(): boolean;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}
interface Doc {
  querySelector(sel: string): HTMLElement | null;
  querySelectorAll(sel: string): ArrayLike<HTMLElement>;
}

const card = (cardId: string, cost: number, name: string, remaining: number): CardVM =>
  ({ cardId, cost, name, remaining, initial: 2 }) as CardVM;

function makeState(
  cards: CardVM[],
  settings: Record<string, unknown> = {},
  deckOver: Record<string, unknown> = {},
): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'normal',
      overlayShowDrawn: true,
      overlayDrawOdds: true,
      showSecrets: false,
      showOpponentPanel: true,
      showEffects: false,
      showPlayOrder: false,
      showGrave: false,
      showTimer: false,
      showDiscover: false,
      showSession: false,
      overlayPreview: false,
      ...settings,
    },
    game: { inGame: true, turn: 3, myTurn: true, gameType: 'GT_RANKED' },
    deck: {
      name: '测试卡组',
      source: 'manual',
      unknownCount: 0,
      sideboards: [],
      createdCards: [],
      cards,
      totalRemaining: cards.reduce((n, c) => n + c.remaining, 0),
      handSize: 4,
      topKnown: [],
      bottomKnown: [],
      ...deckOver,
    },
    opp: { handSize: 0, deckCount: 20, played: [], summoned: [], hand: [], deck: [] },
    secrets: null,
    grave: null,
    board: null,
    effects: null,
    discover: null,
    session: null,
    bg: null,
    cloud: null,
    metaStatsSample: false,
  } as unknown as AppState;
}

/** 主列表行：[卡名, ×剩余, pct 列文本, 是否 depleted] */
function mainRows(doc: Doc): [string, string, string, boolean][] {
  return [
    ...(doc.querySelectorAll('#deck-body .row[data-deck-main]') as unknown as HTMLElement[]),
  ].map((el) => [
    el.querySelector('.name')?.textContent ?? '',
    el.querySelector('.cnt')?.textContent ?? '',
    el.querySelector('.pct')?.textContent ?? '',
    el.classList.contains('depleted'),
  ]);
}

test('卡组面板：已抽走的牌灰显留位 / 隐藏两档，以及下一抽概率列', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { renderDeckPanel } = await importRenderer<DeckModule>('overlayConstructed/deck.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    const none = (): null => null;
    initOverlayConstructed({
      soloPanel: null,
      deckPanel: document.querySelector('#deck-panel'),
      oppPanel: document.querySelector('#opp-panel'),
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      discoverSection: none,
      secretSection: none,
      // 墓地分节的真实实现在 overlayHud（另有用例）；这里只需要一个「内容随 state 变」的
      // 替身，验的是 sections.ts 的常驻宿主 + 独立指纹有没有把它更新上去
      graveSection: (side: 'mine' | 'opp') => {
        const cards = (state?.grave as { mine?: { name: string }[] } | null)?.[side as 'mine'] as
          { name: string }[] | undefined;
        if (!cards?.length) return null;
        const el = document.createElement('div');
        el.className = 'grave-block';
        el.textContent = cards.map((c) => c.name).join(' ');
        return el;
      },
      effectsSection: none,
      playOrderSection: none,
      sessionFootPill: none,
      unknownRow: () => document.createElement('div'),
      fillFooterThink: () => {},
      updateTurnElapsed: () => {},
      ensureTurnElapsedTimer: () => {},
      bindOverlayFold: () => {},
      overlayFold: {},
      graveMineCollapsed: false,
      metaForIds: () => ({}),
      metaSourcesForIds: () => ({}),
    });

    const render = (s: AppState): void => {
      state = s;
      invalidateOverlayFps(['deck']);
      renderDeckPanel();
    };

    const cards = [
      card('A', 1, '奥术飞弹', 2),
      card('B', 4, '火球术', 0),
      card('C', 10, '炎爆术', 1),
    ];

    /* ① 灰显档（默认）：抽光的牌留在**原位**并挂 .depleted，列表长度不随抽牌抖动 */
    render(makeState(cards));
    const dimmed = mainRows(document as unknown as Doc);
    assert.deepEqual(
      dimmed.map((r) => [r[0], r[1], r[3]]),
      [
        ['奥术飞弹', '×2', false],
        ['火球术', '×0', true],
        ['炎爆术', '×1', false],
      ],
      '灰显档：三行都在，抽光那行留在第 2 位并 depleted',
    );

    /* ② 隐藏档：回到旧行为，只留牌库里还有的 */
    render(makeState(cards, { overlayShowDrawn: false }));
    assert.deepEqual(
      mainRows(document as unknown as Doc).map((r) => r[0]),
      ['奥术飞弹', '炎爆术'],
    );
    /* ③ 下一抽概率：牌库 3 张、奥术飞弹剩 2 → 2/3 = 66.7%；抽光的牌留空而不是 0.0% */
    render(makeState(cards));
    const pct = new Map(mainRows(document as unknown as Doc).map((r) => [r[0], r[2]]));
    assert.equal(pct.get('奥术飞弹'), '66.7%');
    assert.equal(pct.get('炎爆术'), '33.3%');
    assert.equal(pct.get('火球术'), '', '抽光的牌没有下一抽概率，写 0.0% 会让人以为还能抽到');

    /* ④ 悬停给 2 / 3 抽内累计（tooltip 走 data-tip，锁的是内容不是呈现） */
    const first = document.querySelector(
      '#deck-body .row[data-deck-main] .pct',
    ) as unknown as HTMLElement;
    const tip = first.getAttribute('data-tip') ?? '';
    assert.ok(tip.includes('下一抽 66.7%'), `缺下一抽：${tip}`);
    assert.ok(tip.includes('2 抽内 100.0%'), `缺 2 抽内累计：${tip}`);
    assert.ok(tip.includes('3 抽内 100.0%'), `缺 3 抽内累计：${tip}`);

    /* ⑤ 概率列可关：关掉之后整列**不造节点**，34px 还给卡名（不是留个空槽） */
    render(makeState(cards, { overlayDrawOdds: false }));
    assert.equal(
      (document.querySelectorAll('#deck-body .row[data-deck-main] .pct') as unknown as unknown[])
        .length,
      0,
      '关掉概率后不该再留 .pct 空槽',
    );
    /* ⑥ 重建粒度（docs/12 §4.4）：回合切换只动 #turn-line，主列表节点原样留着 */
    render(makeState(cards));
    const rowBefore = document.querySelector(
      '#deck-body .row[data-deck-main]',
    ) as unknown as HTMLElement;
    const turned = makeState(cards);
    (turned.game as unknown as { turn: number; myTurn: boolean }).turn = 5;
    (turned.game as unknown as { turn: number; myTurn: boolean }).myTurn = false;
    state = turned;
    // 不作废指纹：这正是要验的——结构指纹没变，面板不该重建
    assert.equal(renderDeckPanel(), false, '仅回合变化不该触发整面板重建');
    const rowAfter = document.querySelector(
      '#deck-body .row[data-deck-main]',
    ) as unknown as HTMLElement;
    assert.equal(rowAfter, rowBefore, '主列表行被重建了（回合切换不该动它）');
    assert.ok(
      (document.querySelector('#turn-line')?.textContent ?? '').includes('回合 3'),
      '回合行没跟着更新',
    );

    /* ⑦ 墓地新增一张牌：只动墓地宿主，主列表节点不变 */
    const withGrave = makeState(cards);
    (withGrave as unknown as { grave: unknown }).grave = {
      mine: [{ cardId: 'G1', name: '冰枪术', cost: 3, count: 1 }],
      opp: [],
      pools: null,
    };
    state = withGrave;
    assert.equal(renderDeckPanel(), false, '墓地变化不该触发整面板重建');
    assert.equal(
      document.querySelector('#deck-body .row[data-deck-main]') as unknown as HTMLElement,
      rowBefore,
      '墓地变化把主列表也重建了',
    );
    const graveHost = document.querySelector(
      '[data-sec-host="grave:mine"]',
    ) as unknown as HTMLElement;
    assert.ok(graveHost, '缺墓地常驻宿主');
    assert.ok(
      (graveHost.textContent ?? '').includes('冰枪术'),
      `墓地宿主没更新：${graveHost.textContent}`,
    );

    /* ⑧ B2-16：我方卡组模型已污染（牌库整体变形 / 送进虚空）→ 剩余按上界、不给概率、出告警 */
    render(makeState(cards, {}, { modelTainted: true }));
    assert.deepEqual(
      mainRows(document as unknown as Doc).map((r) => [r[0], r[1], r[3]]),
      [
        ['奥术飞弹', '≤2', false],
        ['火球术', '', false],
        ['炎爆术', '≤1', false],
      ],
      '污染后：张数写上界、抽光的不压暗（本来就不知道）',
    );
    assert.equal(
      (document.querySelectorAll('#deck-body .row[data-deck-main] .pct') as unknown as unknown[])
        .length,
      0,
      '污染后不给抽牌概率',
    );
    const alertLine = document.querySelector('#deck-alert') as unknown as HTMLElement | null;
    const alertText = `${alertLine?.textContent ?? ''} ${alertLine?.getAttribute('data-tip') ?? ''} ${
      document.querySelector('#deck-body')?.textContent ?? ''
    }`;
    assert.ok(
      alertText.includes(ZH['overlay.deckModelTainted']!.slice(0, 6)),
      `缺污染告警：${alertText}`,
    );
  });
});
/* ───────────────────────── WP-4b #5 / #7 / #20 ───────────────────────── */

test('卡组面板：普通模式保留衍生牌裸行 / 牌库顶底已知 / 备牌每组独立折叠', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { renderDeckPanel } = await importRenderer<DeckModule>('overlayConstructed/deck.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    const none = (): null => null;
    /** 面板内点折叠标题时真正写进去的那份键表（与 overlay.ts 的 overlayFold 同形） */
    const overlayFold: Record<string, boolean> = {};
    initOverlayConstructed({
      soloPanel: null,
      deckPanel: document.querySelector('#deck-panel'),
      oppPanel: document.querySelector('#opp-panel'),
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      discoverSection: none,
      secretSection: none,
      graveSection: none,
      effectsSection: none,
      playOrderSection: none,
      sessionFootPill: none,
      unknownRow: () => {
        const el = document.createElement('div');
        el.className = 'row';
        el.dataset.unknownRow = '1';
        return el;
      },
      fillFooterThink: () => {},
      updateTurnElapsed: () => {},
      ensureTurnElapsedTimer: () => {},
      bindOverlayFold: (head: HTMLElement, key: string) => {
        head.dataset.foldKey = key;
      },
      overlayFold,
      graveMineCollapsed: false,
      metaForIds: () => ({}),
      metaSourcesForIds: () => ({}),
    });
    const render = (st: AppState): void => {
      state = st;
      invalidateOverlayFps(['deck']);
      renderDeckPanel();
    };

    const cards = [card('A', 1, '奥术飞弹', 2), card('C', 10, '炎爆术', 1)];
    const created = [
      { cardId: 'G1', name: '幸运币', cost: 0, count: 1 },
      { cardId: 'G2', name: '奥术智慧', cost: 3, count: 2 },
    ];

    /* (1) #5：普通模式不出「获得」分节标题，但衍生牌**行**要留 ——
       它们就在牌库里，底栏「牌库 N」把它们算在内，整段不渲染会让列表张数与底栏对不上。 */
    render(makeState(cards, { uiMode: 'normal' }, { createdCards: created, unknownCount: 1 }));
    assert.deepEqual(
      [
        ...(document.querySelectorAll(
          '#deck-body .row[data-deck-gained]',
        ) as unknown as HTMLElement[]),
      ].map((r) => [r.querySelector('.name')?.textContent, r.querySelector('.cnt')?.textContent]),
      [
        ['幸运币', '×1'],
        ['奥术智慧', '×2'],
      ],
      '普通模式必须保留衍生牌裸行',
    );
    assert.equal(
      (document.querySelector('#deck-body')?.textContent ?? '').includes(ZH['overlay.created']!),
      false,
      '普通模式不出「获得」分节标题（B 级信息）',
    );
    assert.equal(
      document.querySelectorAll('#deck-body .row[data-unknown-row]').length,
      1,
      '未知身份的牌仍是一条裸行',
    );
    // 专家模式：分节标题回来，行还是那两条
    render(makeState(cards, { uiMode: 'expert' }, { createdCards: created, unknownCount: 1 }));
    assert.equal(
      (document.querySelector('#deck-body')?.textContent ?? '').includes(ZH['overlay.created']!),
      true,
    );
    assert.equal(document.querySelectorAll('#deck-body .row[data-deck-gained]').length, 2);

    /* (2) #7：牌库顶 / 底已知（L4）—— 主列表回答「还剩什么」，这两段回答「下一抽是什么」。
       顺序即抽到顺序；右端写来源（位置已由分节标题说明）。 */
    render(
      makeState(
        cards,
        { uiMode: 'normal' },
        {
          topKnown: [
            { cardId: 'T1', name: '寒冰箭', cost: 2, source: 'dredge', position: 'top' },
            { cardId: 'T2', name: '变形术', cost: 4, source: 'reveal' },
          ],
          bottomKnown: [
            { cardId: 'B1', name: '奥术飞弹', cost: 1, source: 'dredge', position: 'bottom' },
          ],
        },
      ),
    );
    assert.deepEqual(
      [
        ...(document.querySelectorAll(
          '#deck-body .row[data-deck-known="top"]',
        ) as unknown as HTMLElement[]),
      ].map((r) => [r.getAttribute('data-card-id'), r.querySelector('.cnt')?.textContent]),
      [
        ['T1', ZH['overlay.deckKnown.dredge']],
        ['T2', ZH['overlay.deckKnown.reveal']],
      ],
      '牌库顶两行按抽到顺序，右端写已知来源',
    );
    assert.deepEqual(
      [
        ...(document.querySelectorAll(
          '#deck-body .row[data-deck-known="bottom"]',
        ) as unknown as HTMLElement[]),
      ].map((r) => r.getAttribute('data-card-id')),
      ['B1'],
    );
    const heads = [
      ...(document.querySelectorAll(
        '#deck-body .sep[data-deck-known]',
      ) as unknown as HTMLElement[]),
    ];
    assert.deepEqual(
      heads.map((h) => [
        h.querySelector('.sep-label')?.textContent,
        h.querySelector('.sep-count')?.textContent,
      ]),
      [
        [ZH['overlay.deckTopKnown'], '×2'],
        [ZH['overlay.deckBottomKnown'], '×1'],
      ],
    );
    // 两段都排在主列表之后、备牌之前（DECK_ORDER.known = 1）
    assert.equal(heads[0]!.style.order, '1');
    // 空数组：整段不出
    render(makeState(cards, { uiMode: 'normal' }));
    assert.equal(document.querySelector('#deck-body [data-deck-known]'), null);

    /* (3) #20：备牌区每组一把折叠钥匙 `spare:<ownerCardId>`；没有自己那把时落回基键 spare */
    const sideboards = [
      {
        ownerCardId: 'ETC_080',
        ownerName: '乐队经理',
        cards: [card('S1', 2, '钢铁之翼', 1)],
      },
      {
        ownerCardId: 'TOY_530',
        ownerName: '千变机甲',
        cards: [card('S2', 3, '模块', 1)],
      },
    ];
    render(makeState(cards, { uiMode: 'normal' }, { sideboards }));
    const sepKeys = [
      ...(document.querySelectorAll('#deck-body .sideboard-head') as unknown as HTMLElement[]),
    ].map((h) => h.getAttribute('data-fold-key'));
    assert.deepEqual(
      sepKeys,
      ['spare:ETC_080', 'spare:TOY_530'],
      '每组必须有自己的折叠键，共用一把会「折起一组，另外几组跟着没了」',
    );
    // 只折起第一组：第二组的行照常铺
    overlayFold['spare:ETC_080'] = true;
    render(makeState(cards, { uiMode: 'normal' }, { sideboards }));
    const blocks = [
      ...(document.querySelectorAll('#deck-body .sideboard-block') as unknown as HTMLElement[]),
    ];
    assert.equal(blocks[0]!.querySelectorAll('.row').length, 0, '折起的那一组不铺行');
    assert.equal(blocks[1]!.querySelectorAll('.row').length, 1, '另一组不得跟着被折起');
    // 基键 spare 作为缺省：没有自己那把钥匙的组跟着它走（工具面板的「备牌」开关写的就是它）
    delete overlayFold['spare:ETC_080'];
    overlayFold.spare = true;
    render(makeState(cards, { uiMode: 'normal' }, { sideboards }));
    assert.deepEqual(
      [
        ...(document.querySelectorAll('#deck-body .sideboard-block') as unknown as HTMLElement[]),
      ].map((b) => b.querySelectorAll('.row').length),
      [0, 0],
      '两组都没有各自的键时，落回基键 spare',
    );
  });
});
