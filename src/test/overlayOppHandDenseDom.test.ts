/**
 * D2-07：对手手牌拥挤态的标记层密排（happy-dom 跑真 `renderOppHandMarkers`）。
 *
 * 真实对局金标里对手 9 张手牌、2 张已揭示：扇形相邻两张牌只隔约 4vh（1080p 上 ~42px），
 * 带卡名的揭示牌胶囊约 150px，把旁边的回合胶囊整枚盖住（截图 h2-opphand9-*：4 对互相压盖），
 * 英文名还被截成「Bloodmag…」。
 *   · ≥7 张：揭示牌胶囊只放回合 + 宝石，卡名进悬停提示；
 *   · ≥9 张：奇数位胶囊向下错一排（扇形贴着屏顶，只能往下错），同一排相邻间距翻倍。
 * 胶囊与真实手牌扇形的对位仍要真机看（交付报告真机复核项）。
 *
 * 渲染层模块级状态绑在首次 import 时的窗口上：本文件只开一次窗口，每次渲染前作废指纹。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { zhDict } from './fixtures/overlayHost';
import { oppHandMarkerDensity } from '../shared/overlay';
import type { AppState, OppHandCardVM } from '../shared/contract/index.js';

const ZH = zhDict();

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface StateModule {
  initOverlayConstructed(host: Record<string, unknown>): void;
  invalidateOverlayFps(keys?: readonly string[]): string[];
}
interface MarkersModule {
  renderOppHandMarkers(): boolean;
}

/** n 张手牌，第 1、4 张（下标）身份已知 */
function hand(n: number): OppHandCardVM[] {
  return Array.from({ length: n }, (_, i) => {
    const base = { turn: 2 * i + 1, origin: 'drawn', pos: i + 1 } as OppHandCardVM;
    if (i === 1) return { ...base, cardId: 'EX1_012', name: 'Bloodmage Thalnos', cost: 2 };
    if (i === 4) return { ...base, cardId: 'EX1_287', name: 'Counterspell', cost: 3 };
    return base;
  });
}

function makeState(n: number): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      overlayEnabled: true,
      overlayScale: 1,
      showOppHandMarkers: true,
      uiMode: 'normal',
      overlayPosOppHandMarkers: { x: -1, y: -1 },
    },
    game: { inGame: true, gameType: 'GT_RANKED' },
    hs: { processRunning: true, hsWindow: { client: {}, updatedAt: 1 } },
    opp: { handSize: n, hand: hand(n) },
  } as unknown as AppState;
}

test('oppHandMarkerDensity：≥7 张去卡名、≥9 张奇数位错层（含爆手牌）', () => {
  for (const n of [1, 3, 6]) {
    for (let i = 0; i < n; i += 1) {
      assert.deepEqual(oppHandMarkerDensity(n, i), { compact: false, lower: false }, `${n}/${i}`);
    }
  }
  for (const n of [7, 8]) {
    for (let i = 0; i < n; i += 1) {
      assert.deepEqual(oppHandMarkerDensity(n, i), { compact: true, lower: false }, `${n}/${i}`);
    }
  }
  for (const n of [9, 10, 12, 15]) {
    for (let i = 0; i < n; i += 1) {
      assert.deepEqual(
        oppHandMarkerDensity(n, i),
        { compact: true, lower: i % 2 === 1 },
        `${n}/${i}`,
      );
    }
  }
});

test('D2-07：对手手牌 ≥7 张时揭示牌胶囊去卡名，≥9 张时奇数位错一排', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { renderOppHandMarkers } = await importRenderer<MarkersModule>(
      'overlayConstructed/oppHandMarkers.js',
    );
    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayConstructed({ soloPanel: null });
    const render = (n: number): HTMLElement[] => {
      state = makeState(n);
      invalidateOverlayFps(['hand']);
      renderOppHandMarkers();
      return [
        ...(document.querySelectorAll(
          '#opp-hand-markers-chips .ohm-chip',
        ) as unknown as HTMLElement[]),
      ];
    };

    // 6 张：间距够，揭示牌照常带卡名，不错层
    const six = render(6);
    assert.equal(six.length, 6);
    assert.ok(six[1]!.querySelector('.ohm-name'), '6 张时揭示牌应带卡名');
    assert.equal(six.filter((c) => c.classList.contains('lower')).length, 0, '6 张不该错层');

    // 7 张：揭示牌只放回合 + 宝石，卡名进悬停提示（标题行）
    const seven = render(7);
    for (const i of [1, 4]) {
      const chip = seven[i]!;
      assert.ok(chip.classList.contains('known'), `第 ${i} 张应是已知牌`);
      assert.ok(chip.querySelector('.ohm-gem'), `第 ${i} 张缺费用宝石`);
      assert.equal(chip.querySelector('.ohm-name'), null, `7 张时第 ${i} 张仍带卡名，会盖住邻居`);
      assert.ok(
        (chip.getAttribute('data-tip-title') ?? '').length > 0,
        '卡名去掉之后悬停提示里必须还有卡名',
      );
    }
    assert.equal(seven.filter((c) => c.classList.contains('lower')).length, 0, '7 张还不用错层');

    // 9 张：奇数位向下错一排，偶数位不动
    const nine = render(9);
    assert.equal(nine.length, 9);
    nine.forEach((chip, i) => {
      assert.equal(chip.classList.contains('lower'), i % 2 === 1, `第 ${i} 张错层不对`);
    });
    assert.equal(nine[1]!.querySelector('.ohm-name'), null);
    assert.equal(nine[1]!.getAttribute('data-tip-title'), 'Bloodmage Thalnos');
  });
});
