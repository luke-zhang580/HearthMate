/**
 * 对手面板的行为测试（happy-dom）：在真 overlay.html 的 `<body>` 里跑真 renderOppPanel，
 * 断言真 DOM，取代对 opp.ts 源码文本做正则匹配的旧写法（docs/12 §5.2 Q3）。
 *
 * 为什么全部塞进一个 withDom：opp.ts 在模块顶层就 `makeTileLazyLoader()`，
 * 那个 IntersectionObserver 绑死在**首次 import 时**的窗口上。窗口一关，
 * 后续用例再 observe 新窗口的节点就是跨窗口操作。所以这里只开一次窗口，
 * 在里面按场景多次渲染——每次渲染前 invalidateOverlayFps() 作废指纹，避免指纹早退。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, OppHandCardVM, OppVM } from '../../shared/types';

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
interface OppModule {
  renderOppPanel(): boolean;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}

/** 只填 renderOppPanel 真正读到的字段；其余由 `as unknown as AppState` 兜住 */
function makeState(opp: Partial<OppVM>, settings: Record<string, unknown> = {}): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'normal',
      showOpponentPanel: true,
      showSecrets: false,
      showEffects: false,
      showPlayOrder: false,
      showOppDeckGuess: false,
      showGrave: false,
      showCounters: false,
      overlayPreview: false,
      ...settings,
    },
    game: { inGame: true, gameType: 'GT_RANKED' },
    opp: {
      klass: 'MAGE',
      name: 'Rival#1',
      handSize: 0,
      deckCount: 20,
      played: [],
      summoned: [],
      hand: [],
      mulliganCount: 0,
      deck: [],
      deckImported: false,
      deckModelReliable: true,
      ...opp,
    },
    secrets: null,
    grave: null,
    board: null,
    effects: null,
    cloud: null,
  } as unknown as AppState;
}

/** happy-dom 的 document 结构面（本工程 tsconfig 不带 lib.dom） */
interface Doc {
  querySelector(sel: string): HTMLElement | null;
  querySelectorAll(sel: string): ArrayLike<HTMLElement>;
}

/** 手牌行文本：[卡名, 右端胶囊]，顺序即 DOM 顺序（按 data-opp-hand 定位，不靠分节标题猜） */
function handRows(doc: Doc): [string, string][] {
  return [
    ...(doc.querySelectorAll('#opp-body .row[data-opp-hand]') as unknown as HTMLElement[]),
  ].map((el) => [
    el.querySelector('.name')?.textContent ?? '',
    el.querySelector('.cnt')?.textContent ?? '',
  ]);
}

const card = (over: Partial<OppHandCardVM>): OppHandCardVM =>
  ({ turn: 2, origin: 'drawn', ...over }) as OppHandCardVM;

test('对手手牌逐张：入手回合 / 来源 / 已知高亮 / 久持角标 / 调度换牌数', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { renderOppPanel } = await importRenderer<OppModule>('overlayConstructed/opp.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    const noSection = (): null => null;
    initOverlayConstructed({
      soloPanel: null,
      oppPanel: document.querySelector('#opp-panel'),
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      secretSection: noSection,
      graveSection: noSection,
      effectsSection: noSection,
      playOrderSection: noSection,
      overlayFold: {},
      graveOppCollapsed: false,
    });

    const render = (s: AppState): void => {
      state = s;
      invalidateOverlayFps(['opp']);
      renderOppPanel();
    };

    /* ① 三种来源各一张：起手写「起手」，抽到 / 生成写游戏回合（TURN tag 是半回合，要过 gameRound） */
    render(
      makeState({
        handSize: 3,
        hand: [
          card({ turn: 0, origin: 'start', cardId: 'A', name: '火球术', cost: 4, pos: 1 }),
          // TURN tag 5 = 游戏第 3 回合
          card({ turn: 5, origin: 'drawn', cardId: 'B', name: '奥术飞弹', cost: 1, pos: 2 }),
          card({ turn: 7, origin: 'created', pos: 3, creatorName: '砰砰博士' }),
        ],
      }),
    );
    assert.deepEqual(handRows(document as unknown as Doc), [
      ['火球术', ZH['overlay.oppHandStart']!],
      ['奥术飞弹', '回合 3'],
      [ZH['overlay.oppHandUnknown']!, '回合 4'],
    ]);

    /* ② 身份已知 = .row.known（通道 ①）且带 data-card-id（弹层靠它出卡图）；未知 = .row.unknown + `?` 宝石 */
    const rows = [
      ...document.querySelectorAll('#opp-body .row[data-opp-hand]'),
    ] as unknown as HTMLElement[];
    const known = rows[0]!;
    const unknown = rows[2]!;
    assert.ok(known.classList.contains('known'), '已知牌缺 .known 高亮');
    assert.equal(known.getAttribute('data-card-id'), 'A', '已知牌缺 data-card-id，悬停不出卡图');
    assert.ok(!unknown.classList.contains('known'));
    assert.ok(unknown.classList.contains('unknown'));
    assert.equal(unknown.querySelector('.gem')?.textContent, '?', '未知牌该显示 ? 而不是 0 费');
    // 生成牌挂 i-sparkle 来源标记
    const sparkle = unknown.querySelector('.marks use');
    assert.equal(sparkle?.getAttribute('href'), '#i-sparkle');

    /* ③ 久持（≥4 回合）：整行不压暗，只加 .age-old + 沙漏角标 */
    render(
      makeState({
        handSize: 1,
        hand: [
          card({ turn: 1, origin: 'drawn', cardId: 'C', name: '炎爆术', cost: 10, turnsInHand: 5 }),
        ],
      }),
    );
    const aged = document.querySelector('#opp-body .row[data-opp-hand]') as unknown as HTMLElement;
    assert.ok(aged.classList.contains('age-old'), '久持牌缺 .age-old');
    assert.ok(!aged.classList.contains('depleted'), '久持不是「不可用」，不得整行压暗');
    const markIds = [...aged.querySelectorAll('.marks use')].map((u) => u.getAttribute('href'));
    assert.ok(markIds.includes('#i-hourglass'), `久持缺沙漏角标，实际 ${markIds.join(',')}`);

    /* ④ 调度换牌数：换过才出，0 张不占位 */
    render(
      makeState({
        handSize: 1,
        mulliganCount: 2,
        hand: [card({ cardId: 'D', name: '寒冰箭', cost: 2 })],
      }),
    );
    const sepText = document.querySelector('#opp-body .sep')?.textContent ?? '';
    assert.ok(sepText.includes('调度换 2 张'), `分节标题缺调度换牌数：${sepText}`);
    render(
      makeState({
        handSize: 1,
        mulliganCount: 0,
        hand: [card({ cardId: 'D', name: '寒冰箭', cost: 2 })],
      }),
    );
    assert.ok(!(document.querySelector('#opp-body .sep')?.textContent ?? '').includes('调度换'));

    /* ⑤ 手牌为空：整段不出（不留一个空标题占位） */
    render(makeState({ handSize: 0, hand: [] }));
    assert.deepEqual(handRows(document as unknown as Doc), []);
    assert.ok(
      !(document.querySelector('#opp-body')?.textContent ?? '').includes(ZH['overlay.oppHand']!),
      '手牌为空时不该留下分节标题',
    );

    /* ⑥ 两档都出：普通模式（默认）已在上面验证，专家模式同样要有 */
    render(
      makeState(
        { handSize: 1, hand: [card({ cardId: 'E', name: '变形术', cost: 4 })] },
        { uiMode: 'expert' },
      ),
    );
    assert.deepEqual(handRows(document as unknown as Doc), [['变形术', '回合 1']]);
    /* ⑦ 重建粒度（docs/12 §4.4）：对手抽一张牌只动底栏与计数，行节点不重建 */
    render(
      makeState({
        handSize: 2,
        deckCount: 20,
        hand: [card({ cardId: 'F', name: '火球术', cost: 4 })],
        played: [
          { cardId: 'P', name: '奥术飞弹', cost: 1, count: 1 },
        ] as unknown as OppVM['played'],
      }),
    );
    const handRowBefore = document.querySelector(
      '#opp-body .row[data-opp-hand]',
    ) as unknown as HTMLElement;
    const playedRowBefore = document.querySelector(
      '#opp-body .row[data-opp-played]',
    ) as unknown as HTMLElement;
    const drew = makeState({
      handSize: 3,
      deckCount: 19,
      hand: [card({ cardId: 'F', name: '火球术', cost: 4 })],
      played: [{ cardId: 'P', name: '奥术飞弹', cost: 1, count: 2 }] as unknown as OppVM['played'],
    });
    state = drew;
    // 不作废指纹：这正是要验的——结构没变，只有数在变
    assert.equal(renderOppPanel(), false, '对手抽牌 / 计数变化不该触发整面板重建');
    assert.equal(
      document.querySelector('#opp-body .row[data-opp-hand]') as unknown as HTMLElement,
      handRowBefore,
      '手牌行被重建了',
    );
    assert.equal(
      document.querySelector('#opp-body .row[data-opp-played]') as unknown as HTMLElement,
      playedRowBefore,
      '已使用行被重建了',
    );
    assert.equal(playedRowBefore.querySelector('.cnt')?.textContent, '×2', '已使用计数没原位更新');
    const foot = document.querySelector('#opp-footer')?.textContent ?? '';
    assert.ok(foot.includes('19'), `底栏牌库数没原位更新：${foot}`);
    /* ⑧ 锻造 / 礼物 / 增益三种标记同时出现时都要有出口（P2-29 的后继：
       当年 chip 版的 box-shadow 会把它们抹掉，行版走 marks 槽 + 「+n」溢出） */
    render(
      makeState({
        handSize: 1,
        hand: [
          card({
            cardId: 'M',
            name: '锻造牌',
            cost: 3,
            origin: 'created',
            forged: true,
            gift: true,
            buffs: [{ cardId: 'B1', name: '增益' }],
            turnsInHand: 6,
          }),
        ],
      }),
    );
    const marked = document.querySelector(
      '#opp-body .row[data-opp-hand]',
    ) as unknown as HTMLElement;
    const shown = [...marked.querySelectorAll('.marks use')].map((u) => u.getAttribute('href'));
    const overflow = marked.querySelector('.marks .more');
    // marks 槽最多摆 2 枚，其余进「+n」——但一枚都不能丢
    assert.deepEqual(shown, ['#i-sparkle', '#i-forge'], `前两枚标记不对：${shown.join(',')}`);
    assert.ok(overflow, '溢出的标记必须进「+n」，不能被悄悄吃掉');
    assert.equal(
      overflow?.textContent,
      '+3',
      `礼物 / 增益 / 久持三枚应进溢出：${overflow?.textContent}`,
    );
  });
});
