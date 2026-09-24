/**
 * IR-H2-04（用户拍板：战棋从总胜负里拆出来）——悬浮层卡组面板底栏「今日」胶囊。
 *
 * 宿主 `SessionRecapVM` 的 wins / losses / tied 已只算非战棋局。胶囊：
 *   - 今日有非战棋局：面上照旧「今日 W-L」（数字不含战棋）；
 *   - 当天只打了战棋：W-L 走空态（不写「今日 0-0」），面上改写战棋场均名次 + 前四率
 *     （只打 Duo 写 Duo 场均 + 前二率）；键值表补前四率与样本局数；
 *   - IR-F-13：今日会话在卡组面板里仍只有这一处出口（正文不另起一行）。
 * 渲染层入口是页级单例：本文件只 boot 一次悬浮层，按顺序推进。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM, GameVM, SessionRecapVM } from '../shared/contract/index.js';

const ZH = zhDict();
const fill = (key: string, vars: Record<string, string | number>): string =>
  ZH[key]!.replace(/\{(\w+)\}/g, (_m, k: string) => String(vars[k] ?? `{${k}}`));

const game = (p: Partial<GameVM>): GameVM =>
  ({ inGame: true, turn: 5, myTurn: true, myThinkSec: 0, oppThinkSec: 0, ...p }) as GameVM;

const deck = {
  name: '冰法',
  source: 'manual',
  unknownCount: 0,
  sideboards: [],
  createdCards: [],
  cards: [{ cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 }] as CardVM[],
  totalRemaining: 2,
  handSize: 3,
  topKnown: [],
  bottomKnown: [],
} as unknown as DeckVM;

/** 当天只打了三局单人战棋（第 1 / 4 / 5 名）：宿主新口径下胜负全 0 */
const BG_ONLY: SessionRecapVM = {
  wins: 0,
  losses: 0,
  tied: 0,
  bgGames: 3,
  bgAvgPlace: 3.3,
  bgTop1: 1,
  bgTop4: 2,
  bgRatingDelta: 40,
  bgPlaces: [1, 0, 0, 1, 1, 0, 0, 0],
};

test('IR-H2-04：今日胶囊的胜负剔除战棋；只打了战棋时面上改写战棋场均 + 前四率', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const initial: AppState = {
      ...baseOverlayState({ showSession: true }),
      session: BG_ONLY,
      game: game({ gameType: 'GT_RANKED' }),
      deck,
    };
    const host = await bootOverlay(window, initial);
    const pill = (): HTMLElement =>
      document.querySelector('#deck-footer .foot-pill.today') as unknown as HTMLElement;
    try {
      // ① 只打了战棋：不写「今日 0-0」，写战棋场均 3.3 · 前四 67%
      const bgFace = fill('session.todayBg', { avg: '3.3', rate: '67%' });
      assert.ok(pill(), '构筑面板底栏没有「今日」胶囊');
      assert.equal(pill().textContent, bgFace);
      assert.ok(
        !(pill().textContent ?? '').includes(fill('session.today', { w: 0, l: 0 })),
        '只打了战棋时 W-L 应走空态',
      );
      const kv = pill().getAttribute('data-tip-kv') ?? '';
      assert.ok(kv.includes(ZH['session.metric.bgTop4']!), `键值表缺前四率：${kv}`);
      assert.ok(kv.includes('67%'), `键值表缺前四率数值：${kv}`);
      assert.ok(kv.includes(ZH['matches.bgGames']!), `键值表缺样本局数：${kv}`);
      // IR-F-13：卡组面板里今日会话只有底栏一处
      assert.equal(document.querySelector('#deck-body .session-recap'), null);
      assert.equal(
        (document.getElementById('deck-panel')?.textContent ?? '').split(bgFace).length - 1,
        1,
        '今日胶囊的面在卡组面板里出现了不止一次',
      );

      // ② 打完一局构筑（宿主口径：2-1 只数构筑，战棋仍是那三局）：胶囊回到 W-L
      await host.push((s) => ({ ...s, session: { ...BG_ONLY, wins: 2, losses: 1 } }));
      assert.equal(pill().textContent, fill('session.today', { w: 2, l: 1 }));
      assert.ok(
        (pill().getAttribute('data-tip-kv') ?? '').includes(ZH['session.metric.bgTop4']!),
        '有构筑局时战棋项仍在键值表里',
      );

      // ③ 只打 Duo：面上写 Duo 场均 + 前二率
      await host.push((s) => ({
        ...s,
        session: {
          wins: 0,
          losses: 0,
          tied: 0,
          bgGames: 0,
          bgDuoGames: 2,
          bgDuoAvgPlace: 2.5,
          bgDuoTop1: 0,
          bgDuoTop2: 1,
          bgDuoPlaces: [0, 1, 1, 0],
        },
      }));
      assert.equal(pill().textContent, fill('session.todayDuo', { avg: '2.5', rate: '50%' }));
      const duoKv = pill().getAttribute('data-tip-kv') ?? '';
      assert.ok(duoKv.includes(ZH['session.metric.duoTop2']!), `Duo 键值表缺前二率：${duoKv}`);

      // ④ 一局没打：照旧「今日 0-0」
      await host.push((s) => ({
        ...s,
        session: { wins: 0, losses: 0, tied: 0, bgGames: 0 },
      }));
      assert.equal(pill().textContent, fill('session.today', { w: 0, l: 0 }));
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
