/**
 * B1-13：日志摄入异常（`hs.logIngestError`）在悬浮层卡组面板的告警行露出（happy-dom）。
 *
 * UI 规范「日志丢事件」：状态页 `#st-ingest-row` + 悬浮层告警行。移植后悬浮层只看
 * `game.*` 三条告警，Rust 侧解析异常计数又恒 0——补丁改了行格式时记牌器静默不动。
 *
 * 锁两件事：
 *   · 有 `logIngestError` 时 `#deck-alert` 显示 `overlay.logIngest`；
 *   · 只有 `hs.logIngestError` 变了（卡组 / 对局不变）也要重建出这一行——显隐必须进结构指纹。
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

function makeState(
  logIngestError: string | undefined,
  gameExtra: Record<string, unknown> = {},
): AppState {
  const cards = [{ cardId: 'C1', cost: 1, name: '火球术', remaining: 2, initial: 2 } as CardVM];
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      uiMode: 'normal',
      overlayShowDrawn: true,
      overlayDrawOdds: false,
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
    hs: { logIngestError },
    game: { inGame: true, turn: 3, myTurn: true, ...gameExtra },
    deck: {
      name: '测试卡组',
      source: 'manual',
      cards,
      createdCards: [],
      sideboards: [],
      unknownCount: 0,
      hand: [],
      totalRemaining: 2,
      handSize: 0,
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
    metaStatsSample: false,
  } as unknown as AppState;
}

test('B1-13：日志摄入异常在悬浮层告警行露出，且只改它也会重建', async () => {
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

    const alert = (): HTMLElement | null =>
      document.querySelector('#deck-alert') as unknown as HTMLElement | null;

    state = makeState(undefined);
    invalidateOverlayFps(['deck']);
    renderDeckPanel();
    assert.ok(alert()?.classList.contains('hidden'), '正常时没有告警行');

    // 只改 hs.logIngestError：不作废指纹，靠结构指纹自己发现变化
    state = makeState('Power.log: 12 parse errors this game (unrecognized power line: …)');
    assert.equal(renderDeckPanel(), true, '告警显隐是结构性的，必须重建');
    const line = alert();
    assert.ok(line && !line.classList.contains('hidden'), '告警行露出');
    assert.equal(line?.dataset.state, 'err');
    assert.equal(line?.querySelector('.txt')?.textContent, ZH['overlay.logIngest']);

    state = makeState(undefined);
    renderDeckPanel();
    assert.ok(alert()?.classList.contains('hidden'), '恢复后收起');
  });
});

test('C2-09：本局打出序列被截断（playTimelineTruncated）在告警行露出，且只改它也会重建', async () => {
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

    const alert = (): HTMLElement | null =>
      document.querySelector('#deck-alert') as unknown as HTMLElement | null;

    state = makeState(undefined);
    invalidateOverlayFps(['deck']);
    renderDeckPanel();
    assert.ok(alert()?.classList.contains('hidden'), '正常时没有告警行');

    // 只改 game.playTimelineTruncated：显隐进结构指纹，不作废也要重建
    state = makeState(undefined, { playTimelineTruncated: true });
    assert.equal(renderDeckPanel(), true, '告警显隐是结构性的，必须重建');
    const line = alert();
    assert.ok(line && !line.classList.contains('hidden'), '告警行露出');
    assert.equal(line?.dataset.state, 'unknown');
    // §6.4：行内正文 ≤12 字、超出省略，完整文案进 tooltip（renderAlertLine 的 ALERT_MAX_CHARS）
    const full = ZH['overlay.playTimelineTruncated']!;
    assert.ok(full.length > 12, '这条文案本身超过 12 字，行内必然省略');
    const inline = `${full.slice(0, 12)}…`;
    assert.equal(line?.querySelector('.txt')?.textContent, inline);
    assert.equal(line?.getAttribute('data-tip'), full, '完整文案在 tooltip 里');

    // 对局结束（inGame=false）不再提示
    state = makeState(undefined, { inGame: false, playTimelineTruncated: true });
    renderDeckPanel();
    assert.ok(
      alert()?.classList.contains('hidden') ||
        (alert()?.querySelector('.txt')?.textContent !== inline &&
          !(alert()?.getAttribute('data-tip') ?? '').includes(full)),
      '非对局不提示',
    );
  });
});

test('B1-13：overlay.logIngest 两种语言都有', () => {
  for (const locale of ['zh-CN', 'en-US']) {
    const dict = JSON.parse(
      fs.readFileSync(path.join(ROOT, `locales/${locale}.json`), 'utf8'),
    ) as Record<string, string>;
    assert.ok(dict['overlay.logIngest'], `${locale} 缺 overlay.logIngest`);
    assert.ok(dict['status.logIngestError'], `${locale} 缺 status.logIngestError`);
    assert.ok(dict['overlay.playTimelineTruncated'], `${locale} 缺 overlay.playTimelineTruncated`);
  }
});
