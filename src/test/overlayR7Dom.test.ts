/**
 * 第五波（r7，IR2 悬浮层）的入口接线用例：起**真正的悬浮层入口**（fixtures/overlayHost.ts，Tauri 替身），
 * 像宿主一样推 state 帧，断言真 DOM 上的落位 / 显隐 / 文案。
 *
 * 一个文件一个入口（入口是页级单例）：各条按场景顺序推进，每条开头整帧推一份自己的 state、按需改视口。
 * happy-dom 不排版：落位断言读的是渲染层写下的行内像素（面板 left / top、浮窗 left / width），
 * 与 shared/overlay 的几何纯函数同一口径；真实排版另在 scripts/cascade-smoke。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import {
  arenaDraftStagePos,
  arenaDraftStageRect,
  mulliganStatsRects,
  overlayDefaultPanelPos,
  overlayEffectiveScale,
  overlayPanelTopAvoiding,
  overlayStageScale,
} from '../shared/overlay/geometry';
import type {
  AppSettings,
  AppState,
  ArenaOfferCard,
  CardVM,
  DeckVM,
  GameVM,
  OppVM,
} from '../shared/contract/index.js';

const ZH = zhDict();
const MATCH_AT = 1_758_700_000_000;

function game(p: Partial<GameVM> = {}): GameVM {
  return {
    inGame: true,
    turn: 7,
    myTurn: true,
    myThinkSec: 0,
    oppThinkSec: 0,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    matchStartedAt: MATCH_AT,
    ...p,
  } as GameVM;
}

function deck(p: Partial<DeckVM> = {}): DeckVM {
  const cards = [
    { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 },
    { cardId: 'CS2_024', cost: 2, name: '寒冰箭', remaining: 1, initial: 2 },
  ] as CardVM[];
  return {
    name: '冰法',
    code: 'AAA',
    source: 'manual',
    unknownCount: 0,
    sideboards: [],
    createdCards: [],
    cards,
    totalRemaining: 3,
    handSize: 2,
    topKnown: [],
    bottomKnown: [],
    ...p,
  } as unknown as DeckVM;
}

function opp(p: Partial<OppVM> = {}): OppVM {
  return {
    handSize: 2,
    deckCount: 20,
    played: [{ cardId: 'CS2_032', name: '烈焰风暴', cost: 7, count: 1 }],
    summoned: [],
    hand: [
      { turn: 1, origin: 'drawn', pos: 1 },
      { turn: 3, origin: 'drawn', pos: 2 },
    ],
    mulliganCount: 0,
    deck: [],
    deckImported: false,
    deckModelReliable: false,
    ...p,
  } as unknown as OppVM;
}

interface Over {
  settings?: Partial<AppSettings>;
  game?: Partial<GameVM>;
  extra?: Partial<AppState>;
}

/** 一局构筑（天梯标准第 7 回合，跟窗快照在）：普通模式出厂设置 */
function constructed(over: Over = {}): AppState {
  const base = baseOverlayState(over.settings ?? {});
  return {
    ...base,
    hs: { ...base.hs, scene: 'GAMEPLAY', hsWindow: { client: {}, updatedAt: 1 } },
    deck: deck(),
    opp: opp(),
    game: game(over.game),
    ...(over.extra ?? {}),
  } as AppState;
}

const MULLIGAN_HAND = [
  { cardId: 'CS2_029', name: '火球术', cost: 4, pos: 1 },
  { cardId: 'CS2_033', name: '水元素', cost: 4, pos: 2 },
  { cardId: 'LOOT_062', name: '狗头人地卜师', cost: 2, pos: 3 },
  { cardId: 'CS2_024', name: '寒冰箭', cost: 2, pos: 4 },
];

/** 调度期（后手 4 张）：留牌舞台出、评分格叠在换牌展示牌上方 */
function mulligan(over: Over = {}): AppState {
  return constructed({
    ...over,
    game: { turn: 1, myTurn: false, duringMulligan: true, ...(over.game ?? {}) },
    extra: {
      deck: deck({ mulliganHand: MULLIGAN_HAND } as unknown as Partial<DeckVM>),
      ...(over.extra ?? {}),
    },
  });
}

function offerCard(over: Partial<ArenaOfferCard>): ArenaOfferCard {
  return { cardId: 'X', name: 'X', cost: 1, ...over } as ArenaOfferCard;
}

test('r7 悬浮层：贴屏部件与面板互避 / 图例 / 计数器 / 重复计数 / 舞台缩放入口接线', async (t) => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const host = await bootOverlay(window, constructed());
    const el = (sel: string): HTMLElement => {
      const node = document.querySelector(sel) as HTMLElement | null;
      assert.ok(node, `文档里没有 ${sel}`);
      return node;
    };
    const hidden = (sel: string): boolean => el(sel).classList.contains('hidden');
    const px = (v: string): number => Number.parseFloat(v);
    /** 改视口：渲染层读的是裸全局 innerWidth / innerHeight（fixtures/dom 按值搬运，要同步改） */
    const viewport = (width: number, height: number): void => {
      window.happyDOM.setViewport({ width, height });
      Object.assign(globalThis, { innerWidth: width, innerHeight: height });
    };

    try {
      await t.test(
        'IR2-F-05：1280×800 构筑局我方面板缺省落位让到结束回合按钮下方，对手面板仍在上缘 10%',
        async () => {
          viewport(1280, 800);
          await host.push(() => constructed());
          const w = 280 * overlayEffectiveScale(1, 800);
          const want = overlayDefaultPanelPos('right', w, 1280, 800);
          assert.ok(want.y > 80, '前置：16:10 的缺省落位已让到结束回合下方');
          assert.equal(el('#deck-panel').style.top, `${want.y}px`);
          assert.equal(el('#deck-panel').style.left, `${want.x}px`);
          assert.equal(el('#opp-panel').style.top, '80px');
        },
      );

      await t.test(
        'IR2-F-04 / F-18：调度期对手面板让到留牌评分格下方，调度结束回原位；格内字号吃「悬浮层大小」',
        async () => {
          viewport(1280, 800);
          await host.push(() => mulligan());
          assert.equal(hidden('#mulligan-stage'), false, '前置：留牌舞台在屏上');
          const stage = arenaDraftStagePos(null, arenaDraftStageRect(1280, 800), 1280, 800);
          const rects = mulliganStatsRects({
            innerH: 800,
            stageX: stage.x,
            stageY: stage.y,
            count: 4,
            scale: overlayStageScale(1, 1),
          });
          const want = overlayPanelTopAvoiding({ x: 5, y: 80, w: 224 }, rects);
          assert.ok(want > 80, '前置：缺省对手面板压着最左一格');
          assert.equal(el('#opp-panel').style.top, `${want}px`, '对手面板没让到评分格下方');
          assert.ok(px(el('#deck-panel').style.top) >= rects[3]!.y + rects[3]!.h);
          assert.equal(el('#mulligan-stage').style.getPropertyValue('--mulligan-font-scale'), '1');
          // 「悬浮层大小」1.2：格内字号倍率跟着变（此前只乘字号倍率，四档截图逐字节相同）
          await host.push(() => mulligan({ settings: { overlayScale: 1.2 } }));
          assert.equal(
            el('#mulligan-stage').style.getPropertyValue('--mulligan-font-scale'),
            '1.2',
          );
          // 调度结束：让位只在留牌期，面板回到缺省
          await host.push(() => constructed({ game: { turn: 3 } }));
          assert.equal(el('#opp-panel').style.top, '80px', '调度结束后对手面板没回原位');
        },
      );

      await t.test(
        'IR2-F-03：我方面板停在屏顶时奥秘浮窗缩宽 / 左移，右缘不越过面板左缘 − 4（4:3 出厂即压 91px）',
        async () => {
          viewport(1024, 768);
          const secrets = {
            count: 1,
            known: [],
            candidates: [
              {
                cardId: 'EX1_287',
                name: '法术反制',
                cost: 3,
                possible: true,
                triggers: ['SPELL_PLAYED'],
              },
              {
                cardId: 'EX1_294',
                name: '镜像实体',
                cost: 3,
                possible: true,
                triggers: ['MINION_PLAYED'],
              },
            ],
          } as unknown as AppState['secrets'];
          await host.push(() =>
            constructed({
              settings: { overlayPosDeck: { x: 795, y: 77 } },
              extra: { secrets },
            }),
          );
          assert.equal(hidden('#secret-cands'), false, '前置：普通模式贴屏奥秘浮窗在屏上');
          assert.equal(el('#deck-panel').style.left, '795px', '前置：我方面板停在屏顶右侧');
          const box = el('#secret-cands');
          const right = px(box.style.left) + px(box.style.width);
          assert.ok(Number.isFinite(right), `浮窗没写落位：${box.style.left} / ${box.style.width}`);
          assert.ok(right <= 795 - 4, `浮窗右缘 ${right} 仍压住我方面板（左缘 795）`);
        },
      );

      await t.test(
        'IR2-F-07：图例经过分区标题 / 空隙不「放生」，面板上按下即收起，图例按钮是开关',
        async () => {
          viewport(1920, 1080);
          await host.push(() => constructed());
          const pop = el('#card-pop');
          const legendBtn = el('#deck-panel [data-tool="legend"]');
          legendBtn.click();
          assert.equal(pop.classList.contains('hidden'), false, '前置：图例打开');
          assert.ok(pop.classList.contains('text-mode'), '前置：图例占着 #card-pop（文字模式）');
          // 指针掠过卡组面板里的分区标题（不是卡牌锚点）：图例保持文字模式，不被摘宽度类
          const sep = document.createElement('div');
          sep.className = 'sep';
          sep.textContent = '手牌 2 张';
          el('#deck-body').append(sep);
          sep.dispatchEvent(new window.MouseEvent('mouseover', { bubbles: true }));
          assert.ok(pop.classList.contains('text-mode'), '掠过分区标题后图例被「放生」');
          // 再点一次图例按钮：收起
          legendBtn.click();
          assert.ok(pop.classList.contains('hidden'), '图例按钮第二次点击没有收起图例');
          // 重新打开后，在面板上任意处按下：收起
          legendBtn.click();
          assert.equal(pop.classList.contains('hidden'), false);
          sep.dispatchEvent(new window.MouseEvent('mouseover', { bubbles: true }));
          el('#deck-panel .panel-header').dispatchEvent(
            new window.PointerEvent('pointerdown', { bubbles: true, button: 0, buttons: 1 }),
          );
          assert.ok(pop.classList.contains('hidden'), '面板上按下后图例仍挂着');
          // 标题栏是拖拽把手：原地抬起不算拖（IR2-F-14），也不写落位
          const writes = host.count('set_setting');
          document.dispatchEvent(new window.PointerEvent('pointerup', { bubbles: true }));
          await host.settle();
          assert.equal(host.count('set_setting'), writes, '标题栏原地单击提交了一次落位');
          sep.remove();
        },
      );

      await t.test(
        'IR2-F-13：计数器「+N」展开后变「收起」、再点回到 6 枚；换一局自动收起',
        async () => {
          const ids = [
            'fatigue',
            'died',
            'drawn',
            'played',
            'atk',
            'corpses',
            'corpsesSpent',
            'excavate',
            'dragons',
          ];
          const counterModes = Object.fromEntries(
            ids.map((id) => [id, { mine: 'always', opp: 'never' }]),
          ) as unknown as AppSettings['counterModes'];
          const counters = {
            mySpellSchools: [],
            oppSpellSchools: [],
            myTribes: [],
            oppTribes: [],
          } as unknown as AppState['counters'];
          const withCounters = (matchStartedAt = MATCH_AT): AppState =>
            constructed({
              settings: { uiMode: 'expert', showCounters: true, counterModes },
              game: { matchStartedAt },
              extra: { counters },
            });
          await host.push(() => withCounters());
          const more = el('#deck-counter-more');
          const badges = (): number =>
            document.querySelectorAll('#deck-counters .counter-badge').length;
          assert.equal(badges(), 6, '前置：9 枚计数器默认只出 6 枚');
          assert.equal(more.classList.contains('hidden'), false);
          assert.equal(more.textContent, '+3');
          more.click();
          await host.settle();
          assert.equal(badges(), 9, '展开后应全显');
          assert.equal(more.classList.contains('hidden'), false, '展开后「+N」按钮消失，收不回来');
          assert.equal(more.textContent, ZH['overlay.countersCollapse']);
          more.click();
          await host.settle();
          assert.equal(badges(), 6, '「收起」后应回到 6 枚');
          assert.equal(more.textContent, '+3');
          // 展开态不跨局：换一局（matchStartedAt 变）自动回到 6 枚
          more.click();
          await host.settle();
          assert.equal(badges(), 9);
          await host.push(() => withCounters(MATCH_AT + 3_600_000));
          assert.equal(badges(), 6, '展开态被带进了下一局');
        },
      );

      await t.test(
        'IR2-F-19：对手手牌 / 牌库数只在头部胶囊出一次；分区只在漏牌时写「已知 M / N」；我方底栏不重复手牌数',
        async () => {
          await host.push(() => constructed());
          assert.equal(el('#opp-footer').childElementCount, 0, '对手底栏仍重复手牌 / 牌库数');
          const handHead = el('#opp-body .sep[data-opp-hand-head]');
          assert.equal(handHead.querySelector('.sep-count'), null, '计数一致时分区还在写 ×N');
          assert.ok((el('#opp-hp .hud-pill.hand').textContent ?? '').includes('2'));
          assert.equal(document.querySelector('#deck-footer .foot-pill.hand'), null);
          assert.ok(document.querySelector('#deck-footer .foot-pill.deck'), '牌库胶囊不该跟着删');
          // 手牌总数涨到 4、逐张列表仍 2 张：结构不变走原位 patch，分区直说「已知 2 / 4」
          await host.push(() => constructed({ extra: { opp: opp({ handSize: 4 }) } }));
          assert.equal(
            el('#opp-body .sep[data-opp-hand-head] .sep-count').textContent,
            ZH['overlay.oppHandKnownOf']!.replace('{m}', '2').replace('{n}', '4'),
          );
          assert.equal(el('#opp-footer').childElementCount, 0);
        },
      );

      await t.test(
        'IR2-F-17 / F-18：三选一低样本格写「入组样本少」；格内字号倍率 = 字号 × 悬浮层大小',
        async () => {
          await host.push((s) => ({
            ...baseOverlayState({
              memoryReaderEnabled: true,
              cloudStatsEnabled: true,
              overlayScale: 1.4,
            }),
            seq: s.seq,
            hs: {
              processRunning: true,
              scene: 'DRAFT',
              updateSourceConfigured: false,
              arenaOffer: {
                source: 'memory',
                statsMode: 'normal',
                statsContext: 'global',
                cards: [
                  offerCard({ cardId: 'CS2_029', name: '火球术', n: 2400, drawnImpact: 1.2 }),
                  offerCard({ cardId: 'CS2_033', name: '水元素', n: 1800, drawnImpact: -0.4 }),
                  offerCard({
                    cardId: 'LOOT_062',
                    name: '狗头人地卜师',
                    n: 5900,
                    drawnImpact: 0.3,
                    lowData: true,
                  }),
                ],
              },
            } as unknown as AppState['hs'],
          }));
          assert.equal(hidden('#arena-draft-stage'), false, '前置：三选一舞台在屏上');
          assert.equal(
            el('#arena-draft-stage').style.getPropertyValue('--arena-draft-font-scale'),
            '1.4',
          );
          const widgets = [
            ...(document.querySelectorAll(
              '#arena-draft-options .arena-draft-card-widget',
            ) as unknown as HTMLElement[]),
          ];
          assert.equal(widgets.length, 3);
          const low = widgets[2]!.querySelector('.arena-draft-card-head .low');
          assert.ok(low, '低样本格没有「样本少」标记');
          assert.ok(
            (low.textContent ?? '').includes(ZH['arena.lowDeckSample']!),
            `低样本标记没写明口径：${low.textContent}`,
          );
          assert.ok(
            (widgets[2]!.getAttribute('data-tip') ?? '').includes(
              ZH['arena.offerLowDeckSampleTip']!,
            ),
            '格子提示没写明两个口径',
          );
          await host.push(() => constructed());
        },
      );

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
