/**
 * IR-B-07（悬浮层部分）：Duo 局英雄表按队伍口径着色、标出队友。
 *
 * Duo 的名次是队伍名次（1–4）、前二为胜；旧实现按 `place <= 4` 着色，4 支队伍全标「前四」，
 * 我方队伍第 4 名（最后，战绩记 LOST）也是前四配色；队友与 6 名对手同样渲染、看不出谁是队友。
 * Rust 侧 `BgVM.isDuo` / `BgHeroVM.isTeammate` 给出口径，渲染层据此换着色与标记。
 *
 * 起真入口（fixtures/overlayHost），一个进程只能起一次，故单独一个文件。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay } from './fixtures/overlayHost';
import type { AppState, BgHeroVM, BgVM, GameVM } from '../shared/contract/index.js';

const hero = (heroCardId: string, place: number, extra: Partial<BgHeroVM> = {}): BgHeroVM => ({
  heroCardId,
  name: heroCardId,
  health: 30,
  armor: 0,
  place,
  ...extra,
});

test('IR-B-07：Duo 局按前二着色、队友行带标记；单人局仍按前四', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const heroes = [
      hero('H_ME', 3, { isMine: true }),
      hero('H_MATE', 3, { isTeammate: true }),
      hero('H_WIN', 1),
      hero('H_2ND', 2),
      hero('H_4TH', 4),
    ];
    const game = (gameType: string): GameVM =>
      ({ inGame: true, turn: 9, myTurn: true, myThinkSec: 0, oppThinkSec: 0, gameType }) as GameVM;
    const initial: AppState = {
      ...baseOverlayState({ showBgPanel: true }),
      game: game('GT_BATTLEGROUNDS_DUO'),
      bg: { heroes, isDuo: true } as unknown as BgVM,
    };
    const host = await bootOverlay(window, initial);
    const placeClass = (heroId: string): string => {
      const row = document.querySelector(
        `#bg-main .bg-hero-row[data-card-id="${heroId}"]`,
      ) as HTMLElement | null;
      assert.ok(row, `缺 ${heroId} 那一行`);
      const tile = row.querySelector('.bg-place') as HTMLElement | null;
      assert.ok(tile, `${heroId} 缺名次 tile`);
      return tile.className;
    };
    try {
      assert.match(placeClass('H_WIN'), /\btop1\b/);
      assert.match(placeClass('H_2ND'), /\btop4\b/, 'Duo 第 2 名是胜');
      assert.match(placeClass('H_ME'), /\bbottom\b/, 'Duo 第 3 名不是「前四」配色');
      assert.match(placeClass('H_4TH'), /\bbottom\b/, 'Duo 第 4 名（最后）不是「前四」配色');
      const mate = document.querySelector(
        '#bg-main .bg-hero-row[data-card-id="H_MATE"]',
      ) as HTMLElement | null;
      assert.ok(mate?.classList.contains('teammate'), '队友行带 .teammate');
      assert.ok(mate?.querySelector('.teammate-dot'), '队友行带队伍圆点');
      const me = document.querySelector(
        '#bg-main .bg-hero-row[data-card-id="H_ME"]',
      ) as HTMLElement | null;
      assert.ok(!me?.classList.contains('teammate'), '自己不标队友');

      // 单人局：同样的名次按前四着色
      await host.push((s) => ({
        ...s,
        game: game('GT_BATTLEGROUNDS'),
        bg: { heroes: heroes.map((h) => ({ ...h, isTeammate: undefined })) } as unknown as BgVM,
      }));
      assert.match(placeClass('H_ME'), /\btop4\b/, '单人第 3 名是前四');
      assert.match(placeClass('H_4TH'), /\btop4\b/);
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
