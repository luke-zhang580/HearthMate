/**
 * IR-C-14（= IR-G-08，用户拍板）：竞技场对局里卡组行 tooltip 的「胜率」一列只留竞技场口径。
 *
 * 宿主（`Stores::meta_shard` → `merge_arena_meta_exclusive`）在竞技场对局里把竞技场表外 / 样本不足的
 * 牌的构筑 `wr` 清掉并标 `wrReliable: false`，来源也撤掉。渲染层据此写「胜率 —（竞技场样本不足）」，
 * 不挂任何 Firestone 构筑注记；构筑对局里同样的形状（云端 reliable=false 不带值）不写这一行。
 *
 * 同 overlayDeckDom：只开一次窗口（deck.ts 顶层建了 IntersectionObserver，绑死在首次 import 的窗口上）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import type { AppState, CardVM } from '../shared/contract/index.js';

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
interface DeckModule {
  renderDeckPanel(): boolean;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: unknown): HTMLElement;
}

const card = (cardId: string, cost: number, name: string): CardVM =>
  ({ cardId, cost, name, remaining: 1, initial: 1 }) as CardVM;

const CARDS = [
  card('CS2_029', 4, '火球术'),
  card('CS2_033', 4, '水元素'),
  card('EX1_277', 1, '奥术飞弹'),
];

function makeState(gameType: string): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'normal',
      overlayShowDrawn: true,
      overlayDrawOdds: true,
      showSecrets: false,
      showOpponentPanel: true,
      showEffects: false,
      showPlayOrder: false,
      showGrave: false,
      showTimer: false,
      showDiscover: false,
      showSession: false,
      overlayPreview: false,
    },
    game: { inGame: true, turn: 3, myTurn: true, gameType },
    deck: {
      name: '测试卡组',
      source: 'manual',
      unknownCount: 0,
      sideboards: [],
      createdCards: [],
      cards: CARDS,
      totalRemaining: CARDS.length,
      handSize: 4,
      topKnown: [],
      bottomKnown: [],
    },
    opp: { handSize: 0, deckCount: 20, played: [], summoned: [], hand: [], deck: [] },
    secrets: null,
    grave: null,
    board: null,
    effects: null,
    discover: null,
    session: null,
    bg: null,
    cloud: null,
    // 宿主竞技场对局的输出形状：表内换竞技场胜率（来源 local）；样本不足 / 表外清掉 wr、标 wrReliable=false
    metaStats: {
      CS2_029: { wr: 58, wrN: 5000, wrReliable: true, mullKeep: 40 },
      CS2_033: { wrN: 40, wrReliable: false, mullKeep: 30 },
      EX1_277: { wrReliable: false },
    },
    metaStatsSources: {
      CS2_029: { wr: 'local', mullKeep: 'cloud' },
      CS2_033: { mullKeep: 'cloud' },
      EX1_277: {},
    },
    metaStatsSample: false,
  } as unknown as AppState;
}

test('竞技场对局：表外 / 样本不足的牌写「胜率 —（竞技场样本不足）」，不挂构筑注记；构筑对局不写', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { buildCardRow } = await importRenderer<CardRowModule>('shared/cardRow.js');
    const { renderDeckPanel } = await importRenderer<DeckModule>('overlayConstructed/deck.js');

    let state: AppState | null = null;
    initSharedState(() => state);
    const none = (): null => null;
    initOverlayConstructed({
      soloPanel: null,
      deckPanel: document.querySelector('#deck-panel'),
      oppPanel: document.querySelector('#opp-panel'),
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: unknown) =>
        buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
      tEnum: (prefix: string, raw?: string) => ZH[`${prefix}.${raw}`] ?? raw ?? '',
      discoverSection: none,
      secretSection: none,
      graveSection: none,
      effectsSection: none,
      playOrderSection: none,
      sessionFootPill: none,
      unknownRow: () => document.createElement('div'),
      fillFooterThink: () => {},
      updateTurnElapsed: () => {},
      ensureTurnElapsedTimer: () => {},
      bindOverlayFold: () => {},
      overlayFold: {},
      graveMineCollapsed: false,
      metaForIds: () => ({}),
      metaSourcesForIds: () => ({}),
    });

    const tips = (): Map<string, string> => {
      const rows = [
        ...(document.querySelectorAll(
          '#deck-body .row[data-deck-main]',
        ) as unknown as HTMLElement[]),
      ];
      return new Map(
        rows.map((row) => [
          row.dataset.cardId ?? '',
          row.querySelector('.pct')?.getAttribute('data-tip') ?? '',
        ]),
      );
    };
    const lowSample = ZH['meta.wrArenaLowSample'] ?? '';
    assert.ok(lowSample.includes('—'), '文案要写「—」');

    state = makeState('GT_ARENA');
    invalidateOverlayFps(['deck']);
    renderDeckPanel();
    const arena = tips();
    assert.ok(
      arena.get('CS2_029')?.includes('胜率 58'),
      `表内：竞技场胜率 ${arena.get('CS2_029')}`,
    );
    for (const id of ['CS2_033', 'EX1_277']) {
      const tip = arena.get(id) ?? '';
      assert.ok(tip.includes(lowSample), `${id}：要写「竞技场样本不足」：${tip}`);
      assert.ok(!tip.includes('Firestone'), `${id}：不挂构筑注记：${tip}`);
    }
    const sampleN = (n: number): string => (ZH['meta.sampleN'] ?? '').replace('{n}', String(n));
    assert.ok(arena.get('CS2_033')?.includes(sampleN(40)), '有竞技场样本数就带上');
    // 「竞技场样本不足」本身含「样本」二字（上面刚断言过要写它），这里只锁「样本 N」计数不出现
    const sampleCount = new RegExp(`${(ZH['meta.sampleN'] ?? '').replace('{n}', '')}\\d`);
    assert.doesNotMatch(arena.get('EX1_277') ?? '', sampleCount, '表外没有样本数');

    state = makeState('GT_RANKED');
    invalidateOverlayFps(['deck']);
    renderDeckPanel();
    const ranked = tips();
    assert.ok(!(ranked.get('CS2_033') ?? '').includes(lowSample), '构筑对局不写竞技场样本不足');
  });
});
