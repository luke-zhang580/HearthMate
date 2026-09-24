/**
 * 第三波（r5）悬浮层包的入口接线用例：起**真正的悬浮层入口**（fixtures/overlayHost.ts，Tauri 替身），
 * 像宿主一样推 state 帧 / 热键事件，断言真 DOM。
 *
 * 一个文件一个入口（入口是页级单例，同进程二次 import 会串状态）：各条按场景顺序推进，每条开头
 * 整帧推一份自己的 state（不依赖上一条留下的数据），结束前把热键收起的面板放回来。
 * happy-dom 不加载样式表：涉及 CSS 的断言另见 overlayUiLocks / tokens 等样式锁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type {
  AppSettings,
  AppState,
  BgVM,
  CardVM,
  DeckVM,
  GameVM,
  OppVM,
} from '../shared/contract/index.js';

const ZH = zhDict();

const MATCH_AT = 1_758_600_000_000;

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

function deck(): DeckVM {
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
    handSize: 3,
    topKnown: [],
    bottomKnown: [],
  } as unknown as DeckVM;
}

function opp(p: Partial<OppVM> = {}): OppVM {
  return {
    handSize: 4,
    deckCount: 20,
    played: [{ cardId: 'CS2_032', name: '烈焰风暴', cost: 7, count: 1 }],
    summoned: [],
    hand: [],
    mulliganCount: 0,
    deck: [],
    deckImported: false,
    deckModelReliable: false,
    ...p,
  } as unknown as OppVM;
}

interface StateOver {
  settings?: Partial<AppSettings>;
  game?: Partial<GameVM>;
  hs?: Partial<AppState['hs']>;
  extra?: Partial<AppState>;
}

/** 一局构筑（天梯标准第 7 回合）：卡组两种牌、对手打出过一张 */
function constructed(over: StateOver = {}): AppState {
  const base = baseOverlayState(over.settings ?? {});
  return {
    ...base,
    hs: { ...base.hs, scene: 'GAMEPLAY', ...(over.hs ?? {}) },
    deck: deck(),
    opp: opp(),
    game: game(over.game),
    ...(over.extra ?? {}),
  } as AppState;
}

const BG_HEROES = [
  {
    heroCardId: 'TB_BaconShop_HERO_01',
    name: '我方英雄',
    health: 30,
    armor: 0,
    techLevel: 4,
    isMine: true,
    place: 2,
  },
  { heroCardId: 'TB_BaconShop_HERO_02', name: '对手甲', health: 25, armor: 2, techLevel: 3 },
];

/** 一局战棋（第 7 回合）：卡组 / 对手面板按 deckPanelHiddenForBg / oppPanelHiddenForBg 隐藏 */
function battlegrounds(over: StateOver & { bg?: Partial<BgVM> } = {}): AppState {
  const base = baseOverlayState(over.settings ?? {});
  return {
    ...base,
    hs: { ...base.hs, scene: 'GAMEPLAY', ...(over.hs ?? {}) },
    game: game({ gameType: 'GT_BATTLEGROUNDS', formatType: undefined, ...(over.game ?? {}) }),
    bg: { heroes: BG_HEROES, availableRaces: [], ...(over.bg ?? {}) } as unknown as BgVM,
    ...(over.extra ?? {}),
  } as AppState;
}

test('r5 悬浮层：面板显隐 / 告警出口 / 战棋头部等入口接线', async (t) => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const host = await bootOverlay(window, constructed());
    const el = (sel: string): HTMLElement => {
      const node = document.querySelector(sel) as HTMLElement | null;
      assert.ok(node, `文档里没有 ${sel}`);
      return node;
    };
    const hidden = (sel: string): boolean => el(sel).classList.contains('hidden');
    const tipOf = (sel: string): string => el(sel).getAttribute('data-tip') ?? '';
    const hotkey = (panel: string): Promise<void> =>
      host.emit('overlay-hotkey', { action: 'toggle-panel', panel });

    try {
      await t.test(
        'IR-F-07-r1：卡组面板被热键收起时整局告警转到对手面板告警行，卡组面板可见时不重复',
        async () => {
          const ALERT_KEYS = [
            'overlay.localUnresolved',
            'overlay.pendingOverflow',
            'overlay.logIngest',
          ];
          const alerting: StateOver = {
            game: { localUnresolved: true, pendingOverflow: true },
            hs: { logIngestError: 'bad line format' },
          };
          await host.push(() => constructed(alerting));
          assert.equal(hidden('#deck-panel'), false, '前置：卡组面板可见');
          assert.equal(hidden('#opp-panel'), false, '前置：对手面板可见');
          // ① 卡组面板可见：告警在卡组面板告警行，对手面板不重复
          assert.equal(hidden('#deck-alert'), false, '卡组面板告警行没出');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#deck-alert').includes(ZH[key]!), `卡组面板告警缺 ${key}`);
          assert.ok(hidden('#opp-alert'), '卡组面板可见时对手面板不该重复整局告警');

          // ② 热键收起卡组面板：三条告警转到对手面板告警行（最紧要的 err 上行，其余进 +n 与提示）
          await hotkey('deck');
          assert.ok(hidden('#deck-panel'), '前置：卡组面板被热键收起');
          assert.equal(hidden('#opp-alert'), false, '卡组面板收起后整局告警没有出口');
          assert.equal(el('#opp-alert').dataset.state, 'err');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#opp-alert').includes(ZH[key]!), `对手面板告警缺 ${key}`);
          assert.equal(el('#opp-alert .more').textContent, '+2');

          // ③ 放回卡组面板：告警回到卡组面板，对手面板不再重复
          await hotkey('deck');
          assert.equal(hidden('#deck-panel'), false);
          assert.equal(hidden('#deck-alert'), false);
          assert.ok(hidden('#opp-alert'), '卡组面板放回后对手面板仍重复显示告警');

          // ④ 战棋局：卡组 / 对手面板按战棋口径隐藏，告警走战棋面板告警行（IR-F-07 已接，这里一并锁口径）
          await host.push(() => battlegrounds(alerting));
          assert.ok(hidden('#deck-panel') && hidden('#opp-panel'));
          assert.equal(hidden('#bg-alert'), false, '战棋局整局告警没进战棋面板');
          for (const key of ALERT_KEYS)
            assert.ok(tipOf('#bg-alert').includes(ZH[key]!), `战棋面板告警缺 ${key}`);

          // ⑤ 无告警：各告警行都收起
          await host.push(() => constructed());
          assert.ok(hidden('#deck-alert') && hidden('#opp-alert'));
        },
      );

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
