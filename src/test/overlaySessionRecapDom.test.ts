/**
 * 「今日会话」在悬浮层的两个出口（D2-24）：构筑卡组面板只放 W-L（IR-F-13 起只在底栏「今日」胶囊，
 * 正文不再重复一行），战棋四项只进战棋面板。
 *
 * 旧行为：构筑卡组面板的 `.session-recap` 一行拼进「战棋场均 · 吃鸡 · 前四 · 段位」，
 * `.sep` 又 nowrap 无省略号——英文或字号 1.15 时「… Top 4 2 · MMR +86」被硬裁成「MMI」；
 * 而战棋局里卡组面板是隐藏的，这四项在战棋里反而一个都看不到。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type {
  AppState,
  BgVM,
  CardVM,
  DeckVM,
  GameVM,
  SessionRecapVM,
} from '../shared/contract/index.js';

const ZH = zhDict();
const fill = (key: string, n: string | number): string => ZH[key]!.replace('{n}', String(n));

test('今日会话：构筑面板只在底栏胶囊放 W-L（IR-F-13），战棋四项进战棋面板', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const session: SessionRecapVM = {
      wins: 5,
      losses: 3,
      tied: 0,
      bgGames: 3,
      bgAvgPlace: 4.1,
      bgTop1: 1,
      bgTop4: 2,
      bgRatingDelta: 86,
      // C2-09：今日名次墙（下标 0 = 第 1 名）——此前 Rust 在产出、渲染层零读取
      bgPlaces: [1, 0, 1, 1, 0, 0, 0, 0],
    };
    const game = (p: Partial<GameVM>): GameVM =>
      ({ inGame: true, turn: 5, myTurn: true, myThinkSec: 0, oppThinkSec: 0, ...p }) as GameVM;
    const initial: AppState = {
      ...baseOverlayState({ showSession: true, showBgPanel: true }),
      session,
      game: game({ gameType: 'GT_RANKED' }),
      deck: {
        name: '冰法',
        source: 'manual',
        unknownCount: 0,
        sideboards: [],
        createdCards: [],
        cards: [
          { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 2, initial: 2 },
        ] as CardVM[],
        totalRemaining: 2,
        handSize: 3,
        topKnown: [],
        bottomKnown: [],
      } as unknown as DeckVM,
    };
    const host = await bootOverlay(window, initial);
    try {
      // IR-F-13：构筑面板的今日 W-L 只在底栏「今日」胶囊（§6.1 槽⑦），正文不再另起一行重复同一个数
      assert.equal(
        document.querySelector('#deck-body .session-recap'),
        null,
        '正文仍有今日会话行（与底栏重复）',
      );
      const pill = document.querySelector('#deck-footer .foot-pill.today') as HTMLElement | null;
      assert.ok(pill, '构筑面板底栏没有「今日」胶囊');
      const text = pill.textContent ?? '';
      assert.equal(text, ZH['session.today']!.replace('{w}', '5').replace('{l}', '3'));
      for (const key of ['session.bgAvg', 'session.bgTop1', 'session.bgTop4', 'session.bgRating'])
        assert.ok(!text.includes(ZH[key]!.split(' ')[0]!), `构筑面板胶囊面上混进了战棋项：${text}`);
      assert.ok(pill.querySelector('span'), '文字进内层 span（胶囊图标 + 文案）');
      assert.ok(document.getElementById('bg-session')?.classList.contains('hidden'));

      // 进战棋：卡组面板隐藏，战棋面板顶部出四项
      await host.push((s) => ({
        ...s,
        game: game({ gameType: 'GT_BATTLEGROUNDS', turn: 3 }),
        bg: { heroes: [], availableRaces: [] } as unknown as BgVM,
      }));
      assert.ok(document.getElementById('deck-panel')?.classList.contains('hidden'));
      const bgRecap = document.getElementById('bg-session') as HTMLElement | null;
      assert.ok(bgRecap && !bgRecap.classList.contains('hidden'), '战棋面板没有今日战棋行');
      const bgText = bgRecap.textContent ?? '';
      for (const bit of [
        fill('session.bgAvg', 4.1),
        fill('session.bgTop1', 1),
        fill('session.bgTop4', 2),
        fill('session.bgRating', '+86'),
      ])
        assert.ok(bgText.includes(bit), `战棋行缺「${bit}」：${bgText}`);
      assert.ok(bgRecap.querySelector('.txt'));
      const kv = bgRecap.getAttribute('data-tip-kv') ?? '';
      assert.ok(kv.includes('+86'), '战棋行缺键值表 tip');
      assert.ok(kv.includes(ZH['session.bgPlaces']!), `键值表缺名次分布一行：${kv}`);
      assert.ok(kv.includes('1×1 · 3×1 · 4×1'), `名次分布只列出现过的名次：${kv}`);

      // 设置关掉：两边都不出
      await host.push((s) => ({ ...s, settings: { ...s.settings, showSession: false } }));
      assert.ok(document.getElementById('bg-session')?.classList.contains('hidden'));
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
