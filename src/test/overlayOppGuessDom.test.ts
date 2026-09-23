/**
 * WP-4A / F1-09：对手面板「牌库推测」的逐张概率（happy-dom，真 overlay.html + 真 renderOppPanel）。
 *
 * 锁住：宿主给了概率时，分节标题挂「推测」标签、未见的牌给百分比、按基础费用下回合打不出的
 * 淡化并说明原因、已见的不给概率；宿主只给核心牌（旧口径）时照旧写「已见 / 未见」、不挂标签——
 * 百分比不能在没有「推测」字样的地方冒出来。
 *
 * 与 overlayOppDom 同理只开一次窗口（opp.ts 模块顶层的懒加载器绑死首个窗口）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, OppVM } from '../shared/contract/index.js';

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

function makeState(opp: Partial<OppVM>): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'expert',
      showOpponentPanel: true,
      showSecrets: false,
      showEffects: false,
      showPlayOrder: false,
      showOppDeckGuess: true,
      showGrave: false,
      showCounters: false,
      overlayPreview: false,
    },
    game: { inGame: true, gameType: 'GT_RANKED' },
    opp: {
      klass: 'DRUID',
      name: 'Rival#1',
      handSize: 3,
      deckCount: 20,
      played: [],
      summoned: [],
      hand: [],
      mulliganCount: 0,
      deck: [],
      deckImported: false,
      deckModelReliable: true,
      deckKnown: [],
      ...opp,
    },
    secrets: null,
    grave: null,
    board: null,
    effects: null,
    cloud: null,
  } as unknown as AppState;
}

type Row = HTMLElement & { classList: { contains(c: string): boolean } };

test('牌库推测：有概率时标「推测」并逐张给百分比 / 可打出性；旧口径不挂标签', async () => {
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
    const guessRows = (): Row[] =>
      ([...document.querySelectorAll('#opp-body .row')] as unknown as Row[]).filter(
        (r) => !r.hasAttribute('data-opp-hand') && !r.hasAttribute('data-opp-played'),
      );
    const guessSep = (): HTMLElement | undefined =>
      ([...document.querySelectorAll('#opp-body .sep')] as unknown as HTMLElement[]).find((s) =>
        (s.textContent ?? '').startsWith(ZH['overlay.oppDeckGuess']!),
      );

    /* ① 宿主给了逐张推测 */
    render(
      makeState({
        archetype: { name: '攻击德', matchedCount: 2, confidence: 0.7, historyGames: 6 },
        guess: [
          { cardId: 'A', name: '费伍德树人', cost: 2, seen: false, prob: 0.925, core: true },
          { cardId: 'B', name: '大块头', cost: 7, seen: false, prob: 0.5, unplayable: true },
          { cardId: 'C', name: '污染厨房', cost: 1, seen: true, core: true },
        ],
      }),
    );
    const sep = guessSep();
    assert.ok(sep, '牌库推测分节在');
    const tag = sep.querySelector('.sample-tag.guess-inferred');
    assert.equal(tag?.textContent, ZH['overlay.guessInferred'], '标题旁要挂「推测」');
    assert.equal(ZH['overlay.guessInferred'], '推测');
    assert.ok(
      (sep.getAttribute('data-tip-kv') ?? '').includes(
        ZH['overlay.guessBasis']!.replace('{n}', '6'),
      ),
      '提示里写明推测依据与本机样本局数',
    );
    const rows = guessRows();
    assert.equal(rows.length, 3);
    const pctOf = (r: Row): string => r.querySelector('.pct')?.textContent ?? '';
    assert.equal(pctOf(rows[0]!), '92.5%');
    assert.ok(
      (rows[0]!.querySelector('.pct')?.getAttribute('data-tip') ?? '').includes('推测'),
      '概率的提示也写「推测」',
    );
    assert.equal(pctOf(rows[1]!), '50.0%');
    assert.ok(rows[1]!.classList.contains('guess-unplayable'), '下回合打不出的淡化');
    const tip1 = rows[1]!.getAttribute('data-tip') ?? '';
    assert.ok(tip1.includes(ZH['overlay.guessUnplayable']!), '说明打不出的原因');
    assert.ok(tip1.includes(ZH['overlay.guessLearned']!), '非核心牌注明来自本机历史');
    assert.ok(!rows[0]!.classList.contains('guess-unplayable'));
    assert.equal(pctOf(rows[2]!), '', '已见的不给概率');
    assert.ok(rows[2]!.classList.contains('depleted'));
    assert.equal(rows[2]!.querySelector('.cnt')?.textContent, ZH['overlay.guessSeen']);

    /* ② 旧口径（只有核心牌、没有概率）：不挂「推测」，照旧已见 / 未见 */
    render(
      makeState({
        archetype: { name: '攻击德', matchedCount: 2 },
        guess: [
          { cardId: 'A', name: '费伍德树人', cost: 2, seen: false },
          { cardId: 'C', name: '污染厨房', cost: 1, seen: true },
        ],
      }),
    );
    const oldSep = guessSep();
    assert.ok(oldSep);
    assert.equal(oldSep.querySelector('.guess-inferred'), null, '没有概率就不挂「推测」');
    const oldRows = guessRows();
    assert.equal(oldRows.length, 2);
    assert.equal(oldRows[0]!.querySelector('.pct'), null, '旧口径不出概率列');
    assert.equal(oldRows[0]!.querySelector('.cnt')?.textContent, ZH['overlay.guessUnseen']);
  });
});
