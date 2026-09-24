/**
 * IR-F-04-r1：独立卡组窗（`?panel=deck`）在结算画面保留结果行，不切成等待卡。
 *
 * 对局刚结束时炉石停在结算画面：`hs.scene` 仍是 GAMEPLAY、`game.inGame` 已是 false、`game.result`
 * 已写好胜负。旧口径只看 inGame——独立窗（previewable 恒真）当场进 `data-phase=waiting`：卡组面板
 * 换成等待卡，`body[data-phase=waiting] #turn-line` 又把结算态唯一的出口（§6.13「胜 / 负」行）藏掉，
 * 用户在结算画面看不到这一局的结果。回到主界面（scene 变了）才是真正的局间等待。
 *
 * 单独一个文件：入口一个进程只能起一次（见 fixtures/overlayHost.ts）。happy-dom 不加载样式表，
 * 「被 CSS 藏掉」按样式源码里的 data-phase 隐藏选择器用 Element.matches 判定（同 overlayPanelsIrDom）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, CardVM, DeckVM, GameVM } from '../shared/contract/index.js';

const ZH = zhDict();
const ROOT = path.resolve(__dirname, '../..');

/** 两份悬浮层样式里带 `display: none` 的 `body[data-phase=…]` 选择器（逐条拆开，注释剔除） */
function phaseHideSelectors(): string[] {
  const out: string[] = [];
  for (const rel of [
    'src/renderer/styles/components-overlay.css',
    'src/renderer/styles/overlay.css',
  ]) {
    const css = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!/display:\s*none/.test(m[2]!)) continue;
      for (const sel of m[1]!.split(',').map((s) => s.trim())) {
        if (sel.startsWith('body[data-phase')) out.push(sel);
      }
    }
  }
  assert.ok(out.length >= 4, `只找到 ${out.length} 条 data-phase 隐藏选择器，扫描不作数`);
  return out;
}

const game = (p: Partial<GameVM>): GameVM =>
  ({
    inGame: false,
    turn: 0,
    myTurn: false,
    myThinkSec: 0,
    oppThinkSec: 0,
    gameType: 'GT_RANKED',
    ...p,
  }) as GameVM;

function deck(): DeckVM {
  const cards = [
    { cardId: 'CS2_029', cost: 4, name: '火球术', remaining: 1, initial: 2 },
    { cardId: 'CS2_024', cost: 2, name: '寒冰箭', remaining: 2, initial: 2 },
  ] as CardVM[];
  return {
    name: '冰法',
    source: 'manual',
    unknownCount: 0,
    sideboards: [],
    createdCards: [],
    cards,
    totalRemaining: 3,
    handSize: 4,
    topKnown: [],
    bottomKnown: [],
  } as unknown as DeckVM;
}

test('IR-F-04-r1：独立卡组窗结算画面（scene 仍 GAMEPLAY、inGame=false）保留结果行，回到主界面才进等待态', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const hideSels = phaseHideSelectors();
    const hiddenBy = (el: HTMLElement): string | undefined => hideSels.find((s) => el.matches(s));
    const initial: AppState = {
      ...baseOverlayState({ extraWindows: true, overlayHintsSeen: 9, showTimer: true }),
      hs: {
        processRunning: true,
        scene: 'GAMEPLAY',
        updateSourceConfigured: false,
      } as AppState['hs'],
      deck: deck(),
      game: game({ inGame: true, turn: 9, myTurn: true, matchStartedAt: 1_758_600_000_000 }),
    };
    const host = await bootOverlay(window, initial, { query: 'panel=deck' });
    try {
      assert.ok(document.body.classList.contains('solo-panel'), '没进独立面板模式');
      assert.equal(document.body.dataset.phase, undefined, '对局中不该有阶段标记');
      const turnLine = (): HTMLElement =>
        document.getElementById('turn-line') as unknown as HTMLElement;
      const waiting = (): HTMLElement =>
        document.getElementById('deck-waiting') as unknown as HTMLElement;

      // ① 结算画面：对局已结束（inGame=false、result=WON），炉石还停在 GAMEPLAY
      await host.push((s) => ({
        ...s,
        game: game({ inGame: false, turn: 9, result: 'WON', matchStartedAt: 1_758_600_000_000 }),
      }));
      assert.notEqual(document.body.dataset.phase, 'waiting', '结算画面被切成了局间等待态');
      assert.equal(document.body.dataset.phase, undefined, '结算期不该挂任何阶段标记');
      assert.ok(waiting().classList.contains('hidden'), '结算期不该出等待卡');
      const result = turnLine().querySelector('.turn-result') as HTMLElement | null;
      assert.ok(result, '结算期 #turn-line 没有结果行（§6.13 结算态）');
      assert.equal(result.textContent, ZH['result.WON']);
      assert.ok(result.classList.contains('win'), '胜利结果行要走 win 档（ok 色 + 带字）');
      assert.equal(hiddenBy(turnLine()), undefined, `结果行被「${hiddenBy(turnLine())}」藏掉了`);
      // 这一局的牌表仍在（结算画面回看用），也不被阶段规则藏
      const rows = [
        ...document.querySelectorAll('#deck-body .row[data-deck-main]'),
      ] as unknown as HTMLElement[];
      assert.equal(rows.length, 2, '结算期卡组列表不该被清掉');
      for (const row of rows) assert.equal(hiddenBy(row), undefined, '结算期卡组行被阶段规则藏掉');

      // ② 负局同理（结果行换 loss 档）
      await host.push((s) => ({
        ...s,
        game: game({ inGame: false, turn: 11, result: 'LOST', matchStartedAt: 1_758_600_000_000 }),
      }));
      assert.equal(document.body.dataset.phase, undefined);
      assert.equal(turnLine().querySelector('.turn-result')?.textContent, ZH['result.LOST']);
      assert.equal(hiddenBy(turnLine()), undefined);

      // ③ 回到主界面：这才是局间等待——等待卡出、结果行按 §6.13 收起
      await host.push((s) => ({
        ...s,
        hs: { ...s.hs, scene: 'HUB' },
        game: game({ inGame: false, turn: 11, result: 'LOST', matchStartedAt: 1_758_600_000_000 }),
      }));
      assert.equal(document.body.dataset.phase, 'waiting', '回到主界面没进等待态');
      assert.ok(!waiting().classList.contains('hidden'), '局间等待卡没出');
      assert.ok(hiddenBy(turnLine()), '局间等待态 #turn-line 应被收起');

      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
