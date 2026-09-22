/**
 * 我方手牌区与「一张牌 → 记牌器里受影响的行发光」的行为测试（happy-dom）。
 *
 * 锁的是 WP-3b 的四件事：
 *   · `DeckVM.hand` 逐张成行（来源标记 / 减费「现费←原费」/ 区头计数），行上带 `data-card-id`
 *     ——没有这一行，游戏内悬停与弹层钉住就没有可涂的落点；
 *   · 三档视觉分开：受影响行 `.synergy`、来源行 `.synergy-src`、钉住整组 `.synergy-locked`；
 *   · 面板结构重建（`body.innerHTML = ''`）后高亮不丢：按缓存键集合重涂；
 *   · 弹层收起才清干净。
 *
 * 高亮那几条走的是 overlay.ts 真正用的两个零件（shared/synergy.ts 的会话 + shared/cardPop.ts 的
 * 控制器），接线方式与 overlay.ts 逐点一致；overlay.ts 自己的那几行胶水由文末的源码锁看住
 * （它 import 了 Electron / Tauri 桥，进不了 happy-dom）。
 *
 * 同 overlayDeckDom：deck.ts 顶层就建了 IntersectionObserver、绑死在首次 import 的窗口上，
 * 所以卡组面板相关的场景全在同一个 withDom 里跑，每次渲染前 invalidateOverlayFps 作废指纹。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, CardVM, OwnHandCardVM } from '../../shared/types';
import {
  ownHandCostDelta,
  ownHandSource,
  ownHandTurnLabel,
  OWN_HAND_SOURCE_ICON,
} from '../../shared/overlay';

const ROOT = path.resolve(__dirname, '../../..');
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
interface MulliganModule {
  renderMulliganStage(): { active: boolean; dirty: boolean };
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}
interface SynergyModule {
  applySynergyKeys(
    hoverCardId: string,
    keys: ReadonlySet<string>,
    opts?: { includeSelf?: boolean; locked?: boolean },
  ): void;
  createPopSynergy(): {
    note(cardId: string, det: unknown, possibleIds: string, locked?: boolean): ReadonlySet<string>;
    repaint(locked: boolean): boolean;
    setLocked(locked: boolean): void;
    clear(): void;
    active(): boolean;
  };
}
interface CardPopModule {
  createCardPop(config: Record<string, unknown>): {
    show(cardId: string, anchor: HTMLElement): Promise<void>;
    hide(): void;
    reconcile(): void;
    activeCardId(): string | null;
    isPinned(): boolean;
    bindHoverContainer(container: HTMLElement): void;
  };
}
interface Doc {
  querySelector(sel: string): HTMLElement | null;
  querySelectorAll(sel: string): ArrayLike<HTMLElement>;
}

const all = (doc: Doc, sel: string): HTMLElement[] => [
  ...(doc.querySelectorAll(sel) as unknown as HTMLElement[]),
];

const card = (cardId: string, cost: number, name: string, remaining: number): CardVM =>
  ({ cardId, cost, name, remaining, initial: 2 }) as CardVM;

/** 微任务刷新：show() 里 await 了详情，点击路径还要再等一跳 then 才落到 setPinned */
async function flush(): Promise<void> {
  for (let i = 0; i < 8; i++) await Promise.resolve();
}

function makeState(cards: CardVM[], hand: OwnHandCardVM[] | undefined): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'normal',
      overlayShowDrawn: true,
      overlayDrawOdds: false,
      showSecrets: false,
      showOpponentPanel: true,
      showEffects: false,
      showPlayOrder: false,
      showGrave: false,
      showTimer: false,
      showDiscover: false,
      showSession: false,
      overlayPreview: false,
    },
    game: { inGame: true, turn: 5, myTurn: true, gameType: 'GT_RANKED' },
    deck: {
      name: '测试卡组',
      source: 'manual',
      unknownCount: 0,
      sideboards: [],
      createdCards: [],
      cards,
      hand,
      totalRemaining: cards.reduce((n, c) => n + c.remaining, 0),
      handSize: hand?.length ?? 0,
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

/** 手牌行：[卡名, 右端文本, 标记图标 id 列表, 宝石 class] */
function handRows(doc: Doc): [string, string, string[], string][] {
  return all(doc, '#deck-body .row[data-my-hand]').map((el) => [
    el.querySelector('.name')?.textContent ?? '',
    el.querySelector('.cnt')?.textContent ?? '',
    all(el as unknown as Doc, '.marks use').map((u) => u.getAttribute('href') ?? ''),
    el.querySelector('.gem')?.getAttribute('class') ?? '',
  ]);
}

const HAND: OwnHandCardVM[] = [
  // ① 生成牌（创建者已知）且不是牌库起始牌：生成优先于「牌库外获得」
  { cardId: 'H1', name: '幸运币影', cost: 1, pos: 1, gained: true, creatorName: '神秘访客' },
  // ② 被减费：右端给「现费←原费」，宝石走 cost-down
  { cardId: 'H2', name: '暗言术灭', cost: 3, baseCost: 5, pos: 2, turn: 6, turnsInHand: 2 },
  // ③ 从对手那儿偷来的
  { cardId: 'H3', name: '偷来的牌', cost: 4, pos: 3, gained: true, stolen: true, turn: 4 },
];

test('卡组面板：我方手牌逐张成行，三档协同高亮跨重建与钉住都在', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { renderDeckPanel } = await importRenderer<DeckModule>('overlayConstructed/deck.js');
    const { applySynergyKeys, createPopSynergy } =
      await importRenderer<SynergyModule>('shared/synergy.js');
    const { createCardPop } = await importRenderer<CardPopModule>('shared/cardPop.js');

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
      graveSection: none,
      effectsSection: none,
      playOrderSection: none,
      sessionFootPill: none,
      unknownRow: () => document.createElement('div'),
      fillFooterThink: () => {},
      updateTurnElapsed: () => {},
      ensureTurnElapsedTimer: () => {},
      bindOverlayFold: () => {},
      overlayFoldMark: () => '',
      overlayFold: {},
      graveMineCollapsed: false,
      metaForIds: () => ({}),
      metaSourcesForIds: () => ({}),
    });

    const doc = document as unknown as Doc;
    const render = (s: AppState): void => {
      state = s;
      invalidateOverlayFps(['deck']);
      renderDeckPanel();
    };

    const cards = [card('D1', 2, '神秘访客', 2), card('D2', 6, '暗影狂乱', 1)];

    /* ① 三张手牌各成一行：区头计数、data-card-id、来源标记、减费右端与宝石角标 */
    render(makeState(cards, HAND));
    assert.deepEqual(
      handRows(doc),
      [
        ['幸运币影', '', ['#i-sparkle'], 'gem'],
        ['暗言术灭', '3←5', [], 'gem cost-down'],
        ['偷来的牌', '回合 2', ['#i-steal'], 'gem'],
      ],
      '手牌行的卡名 / 右端 / 来源标记 / 宝石档不对',
    );
    assert.deepEqual(
      all(doc, '#deck-body .row[data-my-hand]').map((el) => el.dataset.cardId),
      ['H1', 'H2', 'H3'],
      '手牌行必须带 data-card-id（高亮与弹层都按它定位）',
    );
    const head = document.querySelector('#deck-body .deck-hand-head') as unknown as HTMLElement;
    assert.ok(head, '缺手牌区头');
    assert.equal(head.querySelector('.sep-label')?.textContent, '手牌 3 张');
    // 区头排在主列表之前（DECK_ORDER.hand = -1 < main = 0）
    assert.equal(head.style.order, '-1');
    assert.equal(
      (document.querySelector('#deck-body .row[data-deck-main]') as unknown as HTMLElement).style
        .order,
      '0',
    );
    /* 手牌为空 / 缺字段时整段不出（契约是可选字段，Rust 侧局外不给这个键） */
    render(makeState(cards, undefined));
    assert.equal(handRows(doc).length, 0, 'deck.hand 缺省时不该造手牌区');
    assert.equal(document.querySelector('#deck-body .deck-hand-head'), null);

    /* ② 弹层路径：详情到达 → 受影响的两行 .synergy、来源行 .synergy-src、来源自身不算受影响 */
    render(makeState(cards, HAND));
    const popSynergy = createPopSynergy();
    const pop = document.querySelector('#card-pop') as unknown as HTMLElement;
    const details = {
      card: { name: '神秘访客', cost: 2 },
      parents: [],
      related: [],
      dynamic: {
        kind: 'affected',
        affectKind: 'costReduce',
        cards: [
          { cardId: 'H1', name: '幸运币影', cost: 1 },
          { cardId: 'H2', name: '暗言术灭', cost: 3 },
        ],
      },
    };
    const ctl = createCardPop({
      pop,
      popSelector: '#card-pop',
      position: () => undefined,
      findAnchor: (cardId: string) =>
        document.querySelector(`[data-card-id="${cardId}"]`) as unknown as HTMLElement | null,
      getCardDetails: async () => details,
      hideWhenDetailAnchorLost: true,
      mouseCtrlPin: false,
      clickToPin: true,
      // overlay.ts 的接线逐点照抄（差别只有定位 / 取详情这类宿主注入项）
      onDetails: (cardId: string, det: unknown, anchor: HTMLElement) => {
        popSynergy.note(cardId, det, anchor.dataset.possibleIds ?? '', ctl.isPinned());
      },
      onPinChange: (pinned: boolean) => {
        popSynergy.setLocked(pinned);
      },
      onHide: () => {
        popSynergy.clear();
      },
    });
    const deckBody = document.querySelector('#deck-body') as unknown as HTMLElement;
    ctl.bindHoverContainer(deckBody);

    const srcRow = document.querySelector('[data-card-id="D1"]') as unknown as HTMLElement;
    await ctl.show('D1', srcRow);
    await flush();
    const marked = (): [string, string[]][] =>
      all(doc, '#deck-body .row[data-card-id]')
        .filter((el) => el.classList.contains('synergy') || el.classList.contains('synergy-src'))
        .map((el) => [
          el.dataset.cardId ?? '',
          [...el.classList].filter((c) => c.startsWith('synergy')).sort(),
        ]);
    // 数组顺序是 DOM 顺序：手牌区整段排在主列表之前
    assert.deepEqual(
      marked(),
      [
        ['H1', ['synergy']],
        ['H2', ['synergy']],
        ['D1', ['synergy-src']],
      ],
      '来源行只该是 .synergy-src，受影响的两张手牌才是 .synergy',
    );

    /* ③ 面板结构重建后高亮仍在：按缓存键集合重涂（render() 里 anyDirty 分支的那一步） */
    const rebuilt = makeState([...cards, card('D3', 1, '心灵之霜', 2)], HAND);
    render(rebuilt);
    assert.equal(
      document.querySelector('#deck-body .synergy'),
      null,
      '前置条件：整建确实清掉了高亮（否则第 ③ 步等于没测）',
    );
    ctl.reconcile();
    assert.equal(popSynergy.repaint(ctl.isPinned()), true);
    assert.deepEqual(
      marked(),
      [
        ['H1', ['synergy']],
        ['H2', ['synergy']],
        ['D1', ['synergy-src']],
      ],
      '结构重建后高亮必须按缓存重涂',
    );

    /* ④ 钉住：整组再加 .synergy-locked（点击固定发生在 show() 之后，靠 onPinChange 换档） */
    assert.equal(ctl.isPinned(), false);
    // 上一步整建换掉了行节点：点击要落在文档里那个新的来源行上（旧节点已脱离 DOM）
    const srcRowLive = document.querySelector('[data-card-id="D1"]') as unknown as HTMLElement;
    assert.notEqual(srcRowLive, srcRow, '前置条件：整建后来源行应是新节点');
    srcRowLive.click();
    await flush();
    assert.equal(ctl.isPinned(), true, 'clickToPin 应已固定');
    assert.deepEqual(
      marked(),
      [
        ['H1', ['synergy', 'synergy-locked']],
        ['H2', ['synergy', 'synergy-locked']],
        ['D1', ['synergy-locked', 'synergy-src']],
      ],
      '钉住时整组要加 .synergy-locked',
    );

    /* ⑤ 收起：三档全清（onHide 才清，不是悬停一变就清） */
    ctl.hide();
    assert.equal(document.querySelector('.synergy'), null);
    assert.equal(document.querySelector('.synergy-src'), null);
    assert.equal(document.querySelector('.synergy-locked'), null);
    assert.equal(popSynergy.active(), false);

    /* ⑥ 游戏内（内存读卡）悬停命中手牌里的牌：那一行就是来源行，includeSelf 让它自己也亮 */
    applySynergyKeys('H1', new Set(['H1', 'D1']), { includeSelf: true });
    const h1 = document.querySelector('[data-card-id="H1"]') as unknown as HTMLElement;
    assert.ok(h1.classList.contains('synergy-src'), '内存悬停命中手牌时该行要成为来源行');
    assert.ok(h1.classList.contains('synergy'), 'includeSelf 时来源行自己也算受影响');
    assert.ok(
      (document.querySelector('[data-card-id="D1"]') as unknown as HTMLElement).classList.contains(
        'synergy',
      ),
    );

    /* ⑦ 费用变化走数值指纹的原位 patch：不重建面板，手牌行的宝石与右端就地改写 */
    render(makeState(cards, HAND));
    const h2Before = document.querySelector('[data-card-id="H2"]') as unknown as HTMLElement;
    const cheaper: OwnHandCardVM[] = [HAND[0]!, { ...HAND[1]!, cost: 2, turnsInHand: 3 }, HAND[2]!];
    state = makeState(cards, cheaper);
    // 不作废指纹：结构没变（身份 / 来源 / 张数都一样），这正是要验的原位 patch 路径
    assert.equal(renderDeckPanel(), false, '只改费用不该触发整面板重建');
    const h2After = document.querySelector('[data-card-id="H2"]') as unknown as HTMLElement;
    assert.equal(h2After, h2Before, '手牌行被重建了（费用变化该走原位 patch）');
    assert.equal(h2After.querySelector('.gem')?.textContent, '2');
    assert.equal(h2After.querySelector('.cnt')?.textContent, '2←5');
    assert.ok((h2After.querySelector('.gem')?.getAttribute('class') ?? '').includes('cost-down'));
  });
});

test('调度舞台：贴牌评分块带 data-card-id，才能成为协同高亮的悬停落点', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { renderMulliganStage } = await importRenderer<MulliganModule>(
      'overlayConstructed/mulligan.js',
    );

    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayConstructed({
      soloPanel: null,
      mulliganStage: document.querySelector('#mulligan-stage'),
      $: (sel: string) => document.querySelector(sel),
      metaForIds: () => ({}),
      metaSourcesForIds: () => ({}),
    });
    state = {
      lang: 'zh-CN',
      i18n: ZH,
      settings: { uiMode: 'normal', overlayFontScale: 1 },
      game: { inGame: true, turn: 1, duringMulligan: true },
      deck: {
        mulliganHand: [
          { cardId: 'M1', name: '奥术飞弹', cost: 1, pos: 1 },
          { cardId: 'M2', name: '火球术', cost: 4, pos: 2 },
          { cardId: 'M3', name: '炎爆术', cost: 10, pos: 3 },
        ],
      },
      metaStatsSample: false,
    } as unknown as AppState;
    invalidateOverlayFps(['mulligan']);

    const res = renderMulliganStage();
    assert.equal(res.active, true, '调度舞台没展示，后面的断言不作数');
    const widgets = all(document as unknown as Doc, '#mulligan-options .mulligan-card-widget');
    assert.equal(widgets.length, 3);
    assert.deepEqual(
      widgets.map((el) => el.dataset.cardId),
      ['M1', 'M2', 'M3'],
      '贴牌评分块必须带 data-card-id',
    );
  });
});

test('overlay.ts 接线：弹层高亮缓存 / 钉住换档 / 重建重涂 / 调度舞台悬停容器都接上了', () => {
  // overlay.ts 引 Electron / Tauri 桥，进不了 happy-dom：这几行胶水只能源码锁。
  // 零匹配守卫：先断言文件读到了，再逐条断言片段存在。
  const src = fs
    .readFileSync(path.join(ROOT, 'src/renderer/src/overlay.ts'), 'utf8')
    .replace(/\r\n/g, '\n');
  assert.ok(src.length > 10000, `overlay.ts 内容异常（${src.length} 字节），扫描不作数`);
  for (const frag of [
    'const popSynergy = createPopSynergy();',
    "popSynergy.note(cardId, det, anchor.dataset.possibleIds ?? '', cardPopCtl.isPinned())",
    'onPinChange: (pinned) => {',
    'popSynergy.setLocked(pinned);',
    'popSynergy.repaint(cardPopCtl.isPinned());',
    'popSynergy.clear();',
    "document.getElementById('mulligan-options')",
  ]) {
    assert.ok(src.includes(frag), `overlay.ts 缺接线：${frag}`);
  }
  // 重涂必须挂在 anyDirty 分支里（面板重建的那一帧），不是随便某处调一次
  const dirtyBlock = src.slice(
    src.indexOf('const anyDirty ='),
    src.indexOf('applyMemHover(anyDirty)'),
  );
  assert.ok(dirtyBlock.length > 80, 'anyDirty 分支没找到，扫描不作数');
  assert.ok(dirtyBlock.includes('popSynergy.repaint('), '重建后的重涂没挂在 anyDirty 分支上');
});

test('我方手牌的三个纯函数：来源优先级、费用变化档、入手回合单位', () => {
  // 来源优先级 偷取 > 生成 > 牌库外获得 > 正常抽到
  assert.equal(ownHandSource({}), 'drawn');
  assert.equal(ownHandSource({ gained: true }), 'gained');
  assert.equal(ownHandSource({ gained: true, creatorName: '神秘访客' }), 'created');
  assert.equal(ownHandSource({ gained: true, creatorName: '神秘访客', stolen: true }), 'stolen');
  assert.equal(OWN_HAND_SOURCE_ICON.drawn, '', '正常抽到不占标记位');

  // 费用变化：没给 baseCost 或与当前费用相同都不算
  assert.equal(ownHandCostDelta({ cost: 3 }), null);
  assert.equal(ownHandCostDelta({ cost: 3, baseCost: 3 }), null);
  assert.equal(ownHandCostDelta({ cost: 3, baseCost: 5 }), 'down');
  assert.equal(ownHandCostDelta({ cost: 5, baseCost: 3 }), 'up');

  // TURN tag 是半回合，必须过 gameRound；调度期入手（0）显示成「起手」而不是「回合 0」
  assert.equal(ownHandTurnLabel({}), null);
  assert.deepEqual(ownHandTurnLabel({ turn: 0 }), { kind: 'start' });
  assert.deepEqual(ownHandTurnLabel({ turn: 1 }), { kind: 'turn', round: 1 });
  assert.deepEqual(ownHandTurnLabel({ turn: 4 }), { kind: 'turn', round: 2 });
  assert.deepEqual(ownHandTurnLabel({ turn: 9 }), { kind: 'turn', round: 5 });
});
