/**
 * 对手手牌标记层的行为测试（WP-2）。
 *
 * 两段：
 *   ① 几何纯函数（Firestone 扇形落位表 + 舞台矩形）——不需要 DOM，直接断言数值；
 *   ② happy-dom 里跑真 `renderOppHandMarkers`，在真 overlay.html 的 `<body>` 上断言真 DOM。
 *
 * 为什么全部塞进一个 withDom：与 overlayOppDom.test.ts 同理——渲染层模块的模块级状态
 * （这里是 `lastFp.hand` 与 `lastStageGeom`）绑在首次 import 时的窗口上。这里只开一次
 * 窗口，每次渲染前 `invalidateOverlayFps(['hand'])` 作废指纹，避免指纹早退把断言喂空。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import {
  handArcOffsetVh,
  handMarkersStageRect,
  oppHandMarkerName,
  oppHandMarkersShouldShow,
  oppHandMarkerTurn,
  OVERLAY_IGNORE_CLOSEST_SEL,
} from '../shared/overlay';
import type { AppState, OppHandCardVM, OppVM } from '../shared/contract/index.js';

const ROOT = path.resolve(__dirname, '../..');
const ZH: Record<string, string> = JSON.parse(
  fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8'),
) as Record<string, string>;

/* ═════════════════════════ ① 几何纯函数 ═════════════════════════ */

test('handArcOffsetVh：1 / 7 / 12 逐字对齐 Firestone 表，>12 按比例映射，越界不抛', () => {
  // n=1：表里唯一一项 left -31 / top 29，× 0.2 → -6.2 / 5.8
  assert.deepEqual(handArcOffsetVh(1, 0), { leftVh: -6.2, topVh: 5.8 });

  // n=7：两端与中点都对上（-106 / -3 / 46 × 0.2）
  assert.deepEqual(handArcOffsetVh(7, 0), { leftVh: -21.2, topVh: 2.2 });
  assert.deepEqual(handArcOffsetVh(7, 3), { leftVh: -5.8, topVh: 6.2 });
  assert.deepEqual(handArcOffsetVh(7, 6), { leftVh: 9.2, topVh: 3.8 });
  // 扇形是拱形：中间那张最靠下
  const mid = handArcOffsetVh(7, 3).topVh;
  assert.ok(mid > handArcOffsetVh(7, 0).topVh && mid > handArcOffsetVh(7, 6).topVh);

  // n=12：表的最后一行（-109 … 53）
  assert.deepEqual(handArcOffsetVh(12, 0), { leftVh: -21.8, topVh: 0.6 });
  assert.deepEqual(handArcOffsetVh(12, 11), { leftVh: 10.6, topVh: 3.6 });

  // n=15（爆手牌）：钳到 12 张表并按比例映射；两端仍贴着扇形两端，中间单调不回头
  assert.deepEqual(handArcOffsetVh(15, 0), handArcOffsetVh(12, 0));
  assert.deepEqual(handArcOffsetVh(15, 14), handArcOffsetVh(12, 11));
  const lefts = Array.from({ length: 15 }, (_, i) => handArcOffsetVh(15, i).leftVh);
  for (let i = 1; i < lefts.length; i += 1) {
    assert.ok(lefts[i]! >= lefts[i - 1]!, `第 ${i} 张回头了：${lefts.join(',')}`);
  }

  // 下标越界 / 空手牌：给保底点而不是抛（VM 迟到一帧不该把整层打爆）
  assert.deepEqual(handArcOffsetVh(3, 99), handArcOffsetVh(3, 2));
  assert.deepEqual(handArcOffsetVh(0, 0), { leftVh: 0, topVh: 5.8 });
  assert.deepEqual(handArcOffsetVh(5, -1), { leftVh: 0, topVh: 5.8 });
});

test('handMarkersStageRect：宽 min(W,H)、高 0.1H、水平居中；竖屏与零尺寸不产出负数', () => {
  assert.deepEqual(handMarkersStageRect(1920, 1080), {
    width: 1080,
    height: 108,
    defaultX: 420,
    defaultY: 0,
  });
  // 1440p 与 21:9 只是同一公式的另两组数（真机三档各验一次，见 docs/REVIEW.md §4.2）
  assert.deepEqual(handMarkersStageRect(2560, 1440), {
    width: 1440,
    height: 144,
    defaultX: 560,
    defaultY: 0,
  });
  assert.deepEqual(handMarkersStageRect(3440, 1440), {
    width: 1440,
    height: 144,
    defaultX: 1000,
    defaultY: 0,
  });
  // 窗口比屏还高（竖屏 / 拉窄）：宽取 W，defaultX 夹到 0，不给负数
  assert.deepEqual(handMarkersStageRect(800, 1200), {
    width: 800,
    height: 120,
    defaultX: 0,
    defaultY: 0,
  });
  // 渲染首帧 innerWidth/innerHeight 可能是 0：不得产出 0 宽 0 高的死舞台
  const zero = handMarkersStageRect(0, 0);
  assert.ok(zero.width >= 1 && zero.height >= 0);
});

test('oppHandMarkerTurn / oppHandMarkerName：调度期口径与卡名宽度预算', () => {
  // 起手牌与「turn 标签还没落」的牌都归调度期，不写「回合 0」这种假精度
  assert.deepEqual(oppHandMarkerTurn({ origin: 'start', turn: 0 }), { kind: 'mulligan' });
  assert.deepEqual(oppHandMarkerTurn({ origin: 'created', turn: 0 }), { kind: 'mulligan' });
  // TURN tag 是半回合，必须过 gameRound：5 → 第 3 回合
  assert.deepEqual(oppHandMarkerTurn({ origin: 'drawn', turn: 5 }), { kind: 'turn', round: 3 });

  // 宽度预算 4：中文四字正好、英文八字符正好，各自不裁
  assert.equal(oppHandMarkerName('火球术'), '火球术');
  assert.equal(oppHandMarkerName('炉石传说'), '炉石传说');
  assert.equal(oppHandMarkerName('Fireball'), 'Fireball');
  // 超出才裁，并补省略号提示「这不是完整卡名」
  assert.equal(oppHandMarkerName('暴风城勇士'), '暴风城勇…');
  assert.ok(oppHandMarkerName('Twisting Nether').endsWith('…'));
});

/* ═════════════════════════ ② 真 DOM ═════════════════════════ */

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface StateModule {
  initOverlayConstructed(host: Record<string, unknown>): void;
  invalidateOverlayFps(keys?: readonly string[]): string[];
}
interface MarkersModule {
  renderOppHandMarkers(): boolean;
  hideOppHandMarkers(): void;
}

const card = (over: Partial<OppHandCardVM>): OppHandCardVM =>
  ({ turn: 3, origin: 'drawn', ...over }) as OppHandCardVM;

/** 5 张：起手已知 / 抽到已知 / 生成带候选池 / 偷走的 / 无 pos 且久持 */
const HAND: OppHandCardVM[] = [
  card({ turn: 0, origin: 'start', pos: 1, cardId: 'A', name: '火球术', cost: 4 }),
  card({ turn: 5, origin: 'drawn', pos: 2, cardId: 'B', name: '暴风城勇士', cost: 7 }),
  card({
    turn: 7,
    origin: 'created',
    pos: 3,
    creatorCardId: 'CRE',
    creatorName: '砰砰博士',
    possibleCards: [
      { cardId: 'P1', name: '导弹', cost: 5 },
      { cardId: 'P2', name: '爆弹', cost: 5 },
    ] as OppHandCardVM['possibleCards'],
  }),
  card({ turn: 9, origin: 'drawn', pos: 4, stolen: true, cardId: 'D', name: '奥术飞弹', cost: 1 }),
  // pos 缺省：排位必须按数组下标，拿 pos 当索引会把这张甩到 0 号位
  card({ turn: 3, origin: 'drawn', turnsInHand: 6, buffs: [{ cardId: 'BF', name: '强化' }] }),
];

function makeState(
  over: { opp?: Partial<OppVM>; settings?: Record<string, unknown>; gameType?: string } = {},
): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      overlayEnabled: true,
      overlayScale: 1,
      showOppHandMarkers: true,
      uiMode: 'normal',
      overlayPosOppHandMarkers: { x: -1, y: -1 },
      ...over.settings,
    },
    game: { inGame: true, gameType: over.gameType ?? 'GT_RANKED' },
    hs: { processRunning: true, hsWindow: { client: {}, updatedAt: 1 } },
    opp: { handSize: HAND.length, hand: HAND, ...over.opp },
  } as unknown as AppState;
}

interface Doc {
  querySelector(sel: string): HTMLElement | null;
  querySelectorAll(sel: string): ArrayLike<HTMLElement>;
}

const chips = (doc: Doc): HTMLElement[] => [
  ...(doc.querySelectorAll('#opp-hand-markers-chips .ohm-chip') as unknown as HTMLElement[]),
];

test('对手手牌标记层：逐张胶囊、扇形落位、dataset 契约、显隐口径', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { renderOppHandMarkers, hideOppHandMarkers } = await importRenderer<MarkersModule>(
      'overlayConstructed/oppHandMarkers.js',
    );

    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayConstructed({ soloPanel: null });

    const render = (s: AppState): boolean => {
      state = s;
      invalidateOverlayFps(['hand']);
      return renderOppHandMarkers();
    };

    const doc = document as unknown as Doc;
    const stage = document.querySelector('#opp-hand-markers') as unknown as HTMLElement;

    /* ① 5 张牌 = 5 枚胶囊，顺序即数组序（不是 pos 序——最后一张根本没有 pos） */
    assert.equal(render(makeState()), true, '首帧应重建 DOM');
    assert.ok(!stage.classList.contains('hidden'), '标记层该显示');
    const list = chips(doc);
    assert.equal(list.length, 5, `应为 5 枚胶囊，实际 ${list.length}`);
    assert.deepEqual(
      list.map((c) => c.getAttribute('data-card-id')),
      ['A', 'B', 'CRE', 'D', null],
      '弹层锚点：已知用本体，未知生成牌用创建者，两者皆无则不设',
    );

    /* ② 落位与 handArcOffsetVh 逐张一致；中间的牌叠在上层 */
    list.forEach((c, i) => {
      const { leftVh, topVh } = handArcOffsetVh(5, i);
      assert.equal(c.style.left, `calc(50% + ${leftVh}vh)`, `第 ${i} 张 left 不对`);
      assert.equal(c.style.top, `${topVh}vh`, `第 ${i} 张 top 不对`);
      // 叠序走自定义属性：内联 z-index 会把 `.ohm-chip:hover` 的抬层永久压死
      assert.equal(c.style.getPropertyValue('--ohm-z'), String(1 + Math.min(i, 5 - 1 - i)));
      assert.equal(c.style.zIndex, '', 'z-index 不得内联写死');
    });
    // 舞台几何按像素写（不靠 CSS vh / max-width），与纯函数同一口径
    const rect = handMarkersStageRect(window.innerWidth, window.innerHeight);
    assert.equal(stage.style.width, `${rect.width}px`);
    assert.equal(stage.style.height, `${rect.height}px`);
    assert.equal(stage.style.left, `${rect.defaultX}px`, '{-1,-1} 哨兵应落到缺省几何');
    assert.equal(stage.style.top, `${rect.defaultY}px`);
    assert.equal(stage.style.transform, '', '舞台不得整体 transform（P2-23）');
    assert.equal(stage.style.getPropertyValue('--ohm-scale'), '1', '缩放只作用到胶囊自身');

    /* ③ 胶囊内容：入手回合 / 来源图标 / 已知身份的费用与卡名 / 增益计数 */
    const [start, known, created, stolen, aged] = list as [
      HTMLElement,
      HTMLElement,
      HTMLElement,
      HTMLElement,
      HTMLElement,
    ];
    assert.equal(start.querySelector('.ohm-turn')?.textContent, ZH['overlay.oppHandMarkMull']);
    // TURN tag 5 = 游戏第 3 回合（半回合换算不得漏）
    assert.equal(known.querySelector('.ohm-turn')?.textContent, 'T3');
    assert.ok(known.classList.contains('known'), '身份已知缺 .known（通道 ①）');
    assert.equal(known.querySelector('.ohm-gem')?.textContent, '7');
    assert.equal(known.querySelector('.ohm-name')?.textContent, '暴风城勇…', '卡名按宽度预算裁');
    assert.ok(!created.classList.contains('known'), '未知生成牌不得标成已知');
    assert.equal(created.querySelector('.ohm-src use')?.getAttribute('href'), '#i-sparkle');
    assert.equal(stolen.querySelector('.ohm-src use')?.getAttribute('href'), '#i-steal');
    assert.equal(aged.querySelector('.ohm-buff use')?.getAttribute('href'), '#i-buff');
    assert.equal(aged.querySelector('.ohm-buff span')?.textContent, '1');
    assert.ok(aged.classList.contains('aged'), '久持（≥4 回合）缺 .aged');

    /* ④ 生成牌的候选池三件套齐全（弹层靠它展开「可能的牌」） */
    assert.equal(created.getAttribute('data-possible-pool'), '1');
    assert.equal(created.getAttribute('data-possible-ids'), 'P1,P2');
    assert.deepEqual(
      JSON.parse(created.getAttribute('data-possible-json') ?? 'null'),
      HAND[2]!.possibleCards,
    );
    // 锁定穿透时按住 Alt 仍要能读到解释：tooltip 是键值表，不是一行长文案
    const kv = JSON.parse(created.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
    assert.ok(
      kv.some(([k]) => k === ZH['overlay.oppHandSource']),
      `tooltip 缺来源行：${JSON.stringify(kv)}`,
    );

    /* ⑤ 穿透白名单：胶囊与拖柄自己就能被 closest 命中，宿主整块不能 */
    assert.ok(
      known.closest(OVERLAY_IGNORE_CLOSEST_SEL),
      '胶囊没进 OVERLAY_IGNORE_CLOSEST_SEL —— CSS 写 pointer-events:auto 也收不到事件',
    );
    const handle = document.querySelector('#opp-hand-markers-handle') as unknown as HTMLElement;
    assert.ok(handle.matches(OVERLAY_IGNORE_CLOSEST_SEL), '拖柄不可命中就没法校准');
    assert.equal(stage.matches(OVERLAY_IGNORE_CLOSEST_SEL), false, '舞台不该整块吃鼠标');
    // 上报矩形上限 64：10 张牌 + 拖柄仍在预算内，「可能的牌」不逐格报
    assert.ok(
      document.querySelectorAll(OVERLAY_IGNORE_CLOSEST_SEL).length < 64,
      '可命中元素数逼近 hm-app 的 64 上限',
    );

    /* ⑥ 指纹：内容没变就不重建（每帧整建会把 hover 中的胶囊抽掉） */
    state = makeState();
    assert.equal(renderOppHandMarkers(), false, '同一份手牌不该重建');

    /* ⑦ 开关关掉 = 宿主 hidden 且清空（DOM 清空必须同步清指纹，O-01） */
    render(makeState({ settings: { showOppHandMarkers: false } }));
    assert.ok(stage.classList.contains('hidden'));
    assert.equal(chips(doc).length, 0);

    /* ⑧ 战棋：没有对手手牌扇形，整层不出 */
    render(makeState({ gameType: 'GT_BATTLEGROUNDS_DUO' }));
    assert.ok(stage.classList.contains('hidden'), '战棋不该出标记层');

    /* ⑨ 手牌为空 / 局外：不留一条空舞台糊在屏幕中央 */
    render(makeState({ opp: { handSize: 0, hand: [] } }));
    assert.ok(stage.classList.contains('hidden'));
    render(makeState());
    assert.ok(!stage.classList.contains('hidden'));
    state = { ...makeState(), game: { inGame: false, gameType: 'GT_RANKED' } } as AppState;
    invalidateOverlayFps(['hand']);
    renderOppHandMarkers();
    assert.ok(stage.classList.contains('hidden'), '对局结束后标记层必须收起');

    /* ⑩ 跟窗快照缺省：拖柄换成「请拖动校准」，不是默默错位 */
    render(makeState());
    const tracked = handle.getAttribute('aria-label');
    assert.equal(tracked, ZH['overlay.dragHandle']);
    state = { ...makeState(), hs: { processRunning: true } } as unknown as AppState;
    invalidateOverlayFps(['hand']);
    renderOppHandMarkers();
    assert.equal(
      handle.getAttribute('aria-label'),
      ZH['overlay.oppHandMarkUntracked'],
      '未跟窗时拖柄要提示需要校准',
    );

    /* ⑪ 主播模式早退：hideOppHandMarkers 直接收起并清空 */
    render(makeState());
    assert.equal(chips(doc).length, 5);
    hideOppHandMarkers();
    assert.ok(stage.classList.contains('hidden'));
    assert.equal(chips(doc).length, 0);
  });
});

test('oppHandMarkersShouldShow：五个条件缺一不可，且独立面板窗永远不出', () => {
  const base = {
    soloPanel: null,
    overlayEnabled: true,
    showOppHandMarkers: true,
    inGame: true,
    battlegrounds: false,
    handLen: 5,
  };
  assert.equal(oppHandMarkersShouldShow(base), true);
  assert.equal(oppHandMarkersShouldShow({ ...base, soloPanel: 'opp' }), false);
  assert.equal(oppHandMarkersShouldShow({ ...base, overlayEnabled: false }), false);
  assert.equal(oppHandMarkersShouldShow({ ...base, showOppHandMarkers: false }), false);
  assert.equal(oppHandMarkersShouldShow({ ...base, inGame: false }), false);
  assert.equal(oppHandMarkersShouldShow({ ...base, battlegrounds: true }), false);
  assert.equal(oppHandMarkersShouldShow({ ...base, handLen: 0 }), false);
});
