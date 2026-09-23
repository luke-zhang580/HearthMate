/**
 * IR-B-06（悬浮层部分）：战棋面板「今日战棋」一行按 gameType 选桶。
 *
 * B3-11 把今日摘要按单人 / Duo 分桶后，`SessionRecapVM.bg*` 只算单人局、Duo 另进 `bgDuo*`；
 * 悬浮层战棋面板只读单人桶——只打 Duo 的玩家这一行整行消失，Duo 局里显示的是单人的数。
 * 口径与主窗状态页（4B `ui/sessionStrip.ts`）一致：当前对局是 Duo 且今天有 Duo 局 → Duo 桶；
 * 否则有单人局看单人桶，只有 Duo 局看 Duo 桶。
 *
 * 起真入口（fixtures/overlayHost），一个进程只能起一次，故单独一个文件。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, BgVM, GameVM, SessionRecapVM } from '../shared/contract/index.js';

const ZH = zhDict();
/** 模板填数；键缺失时给一个不可能出现在界面上的占位，让断言失败而不是抛错 */
const fill = (key: string, n: string | number): string =>
  (ZH[key] ?? `<缺文案键 ${key}>`).replace('{n}', String(n));

test('IR-B-06：战棋面板今日一行——Duo 局看 Duo 桶，单人局单人优先，只打 Duo 时看 Duo 桶', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const both: SessionRecapVM = {
      wins: 0,
      losses: 0,
      tied: 0,
      bgGames: 2,
      bgAvgPlace: 3.5,
      bgTop1: 0,
      bgTop4: 1,
      bgRatingDelta: 20,
      bgDuoGames: 3,
      bgDuoAvgPlace: 2.3,
      bgDuoTop1: 1,
      bgDuoTop2: 2,
      bgDuoRatingDelta: -15,
    };
    const game = (gameType: string): GameVM =>
      ({ inGame: true, turn: 3, myTurn: true, myThinkSec: 0, oppThinkSec: 0, gameType }) as GameVM;
    const bg = { heroes: [], availableRaces: [] } as unknown as BgVM;
    const initial: AppState = {
      ...baseOverlayState({ showSession: true, showBgPanel: true }),
      session: both,
      game: game('GT_BATTLEGROUNDS_DUO'),
      bg,
    };
    const host = await bootOverlay(window, initial);
    const line = (): string => {
      const el = document.getElementById('bg-session') as HTMLElement | null;
      assert.ok(el, '宿主 HTML 缺 #bg-session');
      assert.ok(!el.classList.contains('hidden'), '今日战棋一行被藏了');
      return el.textContent ?? '';
    };
    try {
      // ① Duo 局、两桶都有：看 Duo 桶（场均 / 第一 / 前二 / Duo 分）
      const duo = line();
      for (const bit of [
        fill('session.duoAvg', 2.3),
        fill('session.duoTop1', 1),
        fill('session.duoTop2', 2),
        fill('session.duoRating', '-15'),
      ])
        assert.ok(duo.includes(bit), `Duo 局缺「${bit}」：${duo}`);
      assert.ok(!duo.includes('3.5'), `Duo 局显示了单人场均：${duo}`);

      // ② 单人局、两桶都有：单人优先
      await host.push((s) => ({ ...s, game: game('GT_BATTLEGROUNDS') }));
      const solo = line();
      assert.ok(solo.includes(fill('session.bgAvg', 3.5)), `单人局缺单人场均：${solo}`);
      assert.ok(!solo.includes('2.3'), `单人局显示了 Duo 场均：${solo}`);

      // ③ 今天只打了 Duo（单人桶为空）：哪怕此刻是单人局也看 Duo 桶，不整行消失
      await host.push((s) => ({
        ...s,
        session: {
          wins: 0,
          losses: 0,
          tied: 0,
          bgGames: 0,
          bgDuoGames: 2,
          bgDuoAvgPlace: 1.5,
          bgDuoTop1: 1,
          bgDuoTop2: 2,
        },
      }));
      const onlyDuo = line();
      assert.ok(
        onlyDuo.includes(fill('session.duoAvg', 1.5)),
        `只打 Duo 时缺 Duo 场均：${onlyDuo}`,
      );
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
