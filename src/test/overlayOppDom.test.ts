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
import type { AppState, OppHandCardVM, OppVM } from '../shared/contract/index.js';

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

    /* ③ 久持（满 4 个**游戏回合**，契约 1）：整行不压暗，只加 .age-old + 沙漏角标。
       真实夹具 real-arena-underground-2026-09-10 终局 game.turn=12、入手 TURN 1 的那张
       turnsInHand 是 5（不是 11 个半回合），与回合行的「回合 N」同一把尺子。 */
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
    assert.equal(
      aged.querySelector('.marks use')?.parentElement?.getAttribute('title'),
      ZH['overlay.oppHandAged']!.replace('{n}', '5'),
      '沙漏角标文案按游戏回合数写',
    );
    /* WP-4b #17：久持在键值表里是「在手 · 已在手 5 回合」——
       整句塞进键位、值留空的写法在窄屏与读屏器下只剩半句 */
    assert.equal(
      aged.getAttribute('data-tip-kv'),
      JSON.stringify([
        [ZH['overlay.oppHandSource'], ZH['overlay.oppHandDrawn']],
        [ZH['overlay.oppHandEntered'], ZH['overlay.turn']!.replace('{n}', '1')],
        [ZH['overlay.oppHandHeld'], ZH['overlay.oppHandAged']!.replace('{n}', '5')],
      ]),
    );
    /* 边界：3 个游戏回合不算久持（阈值 OPP_HAND_AGED_TURNS = 4 个游戏回合） */
    render(
      makeState({
        handSize: 1,
        hand: [
          card({ turn: 1, origin: 'drawn', cardId: 'C', name: '炎爆术', cost: 10, turnsInHand: 3 }),
        ],
      }),
    );
    const young = document.querySelector('#opp-body .row[data-opp-hand]') as unknown as HTMLElement;
    assert.ok(!young.classList.contains('age-old'), '3 个游戏回合不该算久持');
    assert.deepEqual(
      [...young.querySelectorAll('.marks use')].map((u) => u.getAttribute('href')),
      [],
    );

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
    // IR2-F-19：手牌 / 牌库数只在头部胶囊出一次，底栏不再重复（清空后 :empty 收起）；
    // 逐张列表漏牌时分区的「已知 M / N」随原位 patch 更新（此前只写底栏，分区计数停在旧值）
    assert.equal(document.querySelector('#opp-footer')?.childElementCount, 0, '底栏仍重复计数');
    assert.equal(
      document.querySelector('#opp-body .sep[data-opp-hand-head] .sep-count')?.textContent,
      ZH['overlay.oppHandKnownOf']!.replace('{m}', '1').replace('{n}', '3'),
      '原位 patch 没更新分区的「已知 M / N」',
    );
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
            buffs: [
              { cardId: 'B1', name: '力量祝福' },
              { cardId: 'B2', name: '王者祝福' },
            ],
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
    // marks 槽 ≤2 枚原样；超过 2 枚只摆优先级最高的 1 枚 +「+n」（IR-H2-06：32px 槽放不下
    // 两枚 14px 图标再加「+n」，「+n」会越界压到右端胶囊）——但一枚都不能丢
    assert.deepEqual(shown, ['#i-sparkle'], `溢出时只留第一枚标记：${shown.join(',')}`);
    assert.ok(overflow, '溢出的标记必须进「+n」，不能被悄悄吃掉');
    assert.equal(
      overflow?.textContent,
      '+4',
      `锻造 / 礼物 / 增益 / 久持四枚应进溢出：${overflow?.textContent}`,
    );
    const overflowTip = overflow?.getAttribute('data-tip') ?? '';
    for (const key of ['legend.mark.forged', 'legend.mark.gift']) {
      assert.ok(overflowTip.includes(ZH[key]!), `「+n」说明缺 ${ZH[key]}：${overflowTip}`);
    }
    /* WP-4b #14：附魔只靠 marks 槽说得出「有几个」，名字必须在键值表里给全 */
    const kv = JSON.parse(marked.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
    assert.deepEqual(
      kv.find(([k]) => k === ZH['legend.mark.buffed']),
      [ZH['legend.mark.buffed'], '力量祝福 · 王者祝福'],
      '手牌行 tooltip 缺附魔名（marks 槽只说得出数量）',
    );
    /* B2-20：对手做过「预备」的手牌有标记，tooltip 说明下回合减费 */
    render(
      makeState({
        handSize: 1,
        hand: [card({ prepared: true })],
      }),
    );
    const prepared = document.querySelector(
      '#opp-body .row[data-opp-hand]',
    ) as unknown as HTMLElement;
    assert.deepEqual(
      [...prepared.querySelectorAll('.marks use')].map((u) => u.getAttribute('href')),
      // IR-F-16：不再借用 HUD 法力胶囊的 i-mana，与手牌标记层 / 图例同源（OPP_HAND_PREPARED_ICON）
      ['#i-bolt'],
      '预备牌缺标记',
    );
    const preparedKv = JSON.parse(prepared.getAttribute('data-tip-kv') ?? '[]') as [
      string,
      string,
    ][];
    assert.deepEqual(
      preparedKv.find(([k]) => k === ZH['legend.mark.prepared']),
      [ZH['legend.mark.prepared'], ZH['overlay.oppHandPrepared']],
    );
  });
});
/* ───────────────────────── WP-4b #6 / #9 / #13 / #18 / #19 ───────────────────────── */

test('对手面板：牌库已知分节 / 存疑套路 / 池名标签 / 已知 M-N 计数', async () => {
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
      bindOverlayFold: () => {},
      overlayFold: {},
      graveOppCollapsed: false,
    });
    const render = (s: AppState): void => {
      state = s;
      invalidateOverlayFps(['opp']);
      renderOppPanel();
    };

    /* (1) 牌库已知（L3）：挖掘 / 斗蛐蛐 / 我方洗入——位置可知时右端写位置，否则写来源。
       这一段是事实，不跟「牌库推测」开关走，两档都出。 */
    render(
      makeState({
        handSize: 0,
        hand: [],
        deckKnown: [
          { cardId: 'D1', name: '寒冰箭', cost: 2, source: 'dredge', position: 'top' },
          { cardId: 'D2', name: '变形术', cost: 4, source: 'joust' },
          { cardId: 'D3', name: '奥术智慧', cost: 3, source: 'shuffledByMe', position: 7 },
        ],
      } as unknown as Partial<OppVM>),
    );
    const knownRows = [
      ...(document.querySelectorAll('#opp-body .row[data-deck-known]') as unknown as HTMLElement[]),
    ];
    assert.deepEqual(
      knownRows.map((r) => [
        r.getAttribute('data-card-id'),
        r.querySelector('.name')?.textContent,
        r.querySelector('.cnt')?.textContent,
      ]),
      [
        ['D1', '寒冰箭', ZH['overlay.deckPosTop']],
        ['D2', '变形术', ZH['overlay.deckKnown.joust']],
        ['D3', '奥术智慧', ZH['overlay.deckPosNth']!.replace('{n}', '7')],
      ],
    );
    const knownHead = document.querySelector(
      '#opp-body .sep[data-deck-known]',
    ) as unknown as HTMLElement;
    assert.equal(knownHead.querySelector('.sep-label')?.textContent, ZH['overlay.oppDeckKnown']);
    assert.equal(knownHead.querySelector('.sep-count')?.textContent, '×3');
    assert.deepEqual(JSON.parse(knownRows[0]!.getAttribute('data-tip-kv') ?? '[]'), [
      [ZH['overlay.deckKnownSource'], ZH['overlay.deckKnown.dredge']],
      [ZH['overlay.deckKnownPosition'], ZH['overlay.deckPosTop']],
    ]);
    // 空数组：整段不出（不留空标题占位）
    render(makeState({ handSize: 0, hand: [], deckKnown: [] } as unknown as Partial<OppVM>));
    assert.equal(document.querySelector('#opp-body [data-deck-known]'), null);

    /* (2) #9：ambiguous 的套路名写成「疑似：X（存疑）」，并在副标题提示里说明理由 */
    render(
      makeState({
        handSize: 0,
        hand: [],
        archetype: { name: '奇迹贼', matchedCount: 5, ambiguous: true },
      } as unknown as Partial<OppVM>),
    );
    const sub = document.querySelector('#opp-sub') as unknown as HTMLElement;
    const chips = [...(sub.querySelectorAll('.sub-chip') as unknown as HTMLElement[])].map(
      (c) => c.textContent ?? '',
    );
    assert.ok(
      chips.includes('疑似：奇迹贼（存疑）（5）'),
      `存疑套路 chip 文案不对：${chips.join(' | ')}`,
    );
    assert.ok(
      (sub.getAttribute('data-tip') ?? '').includes(ZH['overlay.archetypeAmbiguousTip']!),
      '副标题提示没写明「与次名分差很小」',
    );
    // 不存疑时仍是老文案，不得平白给每局都加「（存疑）」
    render(
      makeState({
        handSize: 0,
        hand: [],
        archetype: { name: '奇迹贼', matchedCount: 5 },
      } as unknown as Partial<OppVM>),
    );
    assert.ok(
      [...(document.querySelectorAll('#opp-sub .sub-chip') as unknown as HTMLElement[])].some(
        (c) => c.textContent === '疑似：奇迹贼（5）',
      ),
    );

    /* (3) #13 / #19：未知手牌行的池名标签 + 「已知 M / N」计数 */
    render(
      makeState({
        handSize: 4,
        hand: [
          card({ turn: 2, origin: 'created', pos: 1, poolKey: 'CONCOCTIONS' }),
          card({ turn: 3, origin: 'drawn', cardId: 'H', name: '火球术', cost: 4, pos: 2 }),
        ],
      }),
    );
    const handRowEls = [
      ...(document.querySelectorAll('#opp-body .row[data-opp-hand]') as unknown as HTMLElement[]),
    ];
    assert.equal(
      handRowEls[0]!.querySelector('.pool-tag')?.textContent,
      ZH['pool.CONCOCTIONS'],
      '未知生成牌有具名池时必须显示池名（身份不知道，出自哪个池知道）',
    );
    assert.equal(handRowEls[1]!.querySelector('.pool-tag'), null, '已知身份的牌不挂池名标签');
    assert.equal(
      document.querySelector('#opp-body .sep .sep-count')?.textContent,
      ZH['overlay.oppHandKnownOf']!.replace('{m}', '2').replace('{n}', '4'),
      '逐张列表漏了两张时要直说「已知 2 / 4」，不拿已知数冒充总数',
    );
    // 两个数一致时不再写「×N」（IR2-F-19：手牌总数只在头部胶囊出一次）
    render(makeState({ handSize: 1, hand: [card({ cardId: 'H', name: '火球术', cost: 4 })] }));
    assert.equal(document.querySelector('#opp-body .sep[data-opp-hand-head] .sep-count'), null);

    /* (4) #18：衍生 / 召唤行的机制标记用空格分隔，不连写成一个词 */
    render(
      makeState({
        handSize: 0,
        hand: [],
        summoned: [
          { cardId: 'S1', name: '石化蜥蜴', cost: 2, count: 1, markers: ['TAUNT', 'DEATHRATTLE'] },
        ] as unknown as OppVM['summoned'],
      }),
    );
    const summonedRow = [
      ...(document.querySelectorAll('#opp-body .row') as unknown as HTMLElement[]),
    ].find((r) => r.getAttribute('data-card-id') === 'S1');
    assert.ok(summonedRow, '缺衍生 / 召唤行');
    assert.equal(
      summonedRow!.querySelector('.cnt')?.textContent,
      `${ZH['marker.TAUNT']} ${ZH['marker.DEATHRATTLE']} ×1`,
      '机制标记连写会把「嘲讽亡语」糊成一个词',
    );
  });
});
