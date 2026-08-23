/**
 * 悬浮层构筑 / 对手 / 竞技场选秀面板。
 */
import { currentState } from './shared/context.js';
import { t, fmt, tOr, fmtOr, displayDeckName, isArenaGameType } from './shared/i18n.js';
import { contentFp } from './shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader, type TileLazyLoader } from './shared/dom.js';
import type { CardRowOpts } from './shared/cardRow.js';
import {
  COST_BUCKETS,
  costBucketIndex,
  drawCumHint,
  oppCreatedLinkKeys,
  remainingDeckLinkKeys,
  cardLinkedToOpp,
  chipLinkedToDeck,
  constructedSliceSuffix,
  metaOf,
  metaNum,
  metaSourceOf,
  metaSampleSuffix,
  lookupArchetypeStat,
  arenaOfferWrTone,
  drawAtLeastOneProb,
} from './overlayMath.js';

export interface OverlayConstructedHost {
  soloPanel: string | null;
  deckPanel: HTMLElement;
  oppPanel: HTMLElement;
  bgPanel: HTMLElement | null;
  arenaDraftPanel: HTMLElement | null;
  handMarksStrip: HTMLElement | null;
  $(sel: string): HTMLElement;
  mkRow(opts: CardRowOpts): HTMLElement;
  setActiveTileLoader(loader: TileLazyLoader | null): void;
  tEnum(prefix: string, raw?: string): string;
  api: OverlayApi;
  render(): void;
  makeKeyboardClickable(el: HTMLElement): void;
  bindOverlayFold(head: HTMLElement, key: string): void;
  overlayFoldMark(key: string): string;
  secretSection(): HTMLElement | null;
  graveSection(side: 'mine' | 'opp'): HTMLElement | null;
  effectsSection(side: 'mine' | 'opp'): HTMLElement | null;
  playOrderSection(side: 'mine' | 'opp'): HTMLElement | null;
  gameChangersSection(side: 'mine' | 'opp'): HTMLElement | null;
  discoverSection(): HTMLElement | null;
  mySecretsSection(): HTMLElement | null;
  currentHandSection(): HTMLElement | null;
  mulliganSection(): HTMLElement | null;
  fillFooterThink(foot: HTMLElement): void;
  unknownRow(count: number): HTMLElement;
  overlayFold: Record<string, boolean>;
  graveMineCollapsed: boolean;
  graveOppCollapsed: boolean;
  metaForIds(ids: string[]): unknown;
  metaSourcesForIds(ids: string[]): unknown;
  updateTurnElapsed(): void;
  ensureTurnElapsedTimer(): void;
  positionPanel(
    panel: HTMLElement,
    pos: { x: number; y: number },
    defX: number,
    defY: number,
  ): { x: number; y: number } | null;
}

let ui: OverlayConstructedHost;
let drawStatsCollapsed = false;
const lastFp = { deck: '', opp: '', hand: '', arena: '' };
const deckTiles = makeTileLazyLoader();
const oppTiles = makeTileLazyLoader();

export function initOverlayConstructed(h: OverlayConstructedHost): void {
  ui = h;
}

function liveState(): AppState | null {
  return currentState();
}

export function drawStatsSection(deck: DeckVM): HTMLElement | null {
  const N = deck.totalRemaining;
  if (!liveState()?.game.inGame || N <= 0 || deck.drawOddsUnreliable) return null; // drawStatsVisible

  // 牌库剩余按费用桶（top-deck 概率只用牌库 remaining）
  const deckBuckets = new Array(COST_BUCKETS.length).fill(0) as number[];
  for (const c of deck.cards) {
    if (c.remaining > 0) deckBuckets[costBucketIndex(c.cost)] += c.remaining;
  }
  // 法力曲线：牌库 remaining + createdCards
  const curveBuckets = deckBuckets.slice();
  for (const c of deck.createdCards) {
    if (c.count > 0) curveBuckets[costBucketIndex(c.cost)] += c.count;
  }
  const curveMax = Math.max(1, ...curveBuckets);

  const wrap = document.createElement('div');
  wrap.className = 'draw-stats-block';

  const head = document.createElement('div');
  head.className = 'sep draw-stats-head';
  head.style.cursor = 'pointer';
  head.textContent = `${drawStatsCollapsed ? '▸' : '▾'} ${t('overlay.drawStats')}`;
  ui.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    drawStatsCollapsed = !drawStatsCollapsed;
    ui.render();
  });
  wrap.append(head);

  if (!drawStatsCollapsed) {
    const badges = document.createElement('div');
    badges.className = 'draw-stats-badges';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const sum = deckBuckets[i];
      const pct = Math.round((sum / N) * 100); // drawBucketPct
      const b = document.createElement('span');
      b.className = 'draw-stats-badge';
      b.textContent = `${COST_BUCKETS[i].label} ${pct}%`;
      b.title = fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n: sum });
      badges.append(b);
    }
    wrap.append(badges);

    const curve = document.createElement('div');
    curve.className = 'mana-curve';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const n = curveBuckets[i];
      const col = document.createElement('div');
      col.className = 'mana-curve-col';
      col.title = fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n });
      const bar = document.createElement('div');
      bar.className = 'mana-curve-bar';
      bar.style.height = `${Math.max(n > 0 ? 8 : 2, Math.round((n / curveMax) * 36))}px`;
      const lab = document.createElement('div');
      lab.className = 'mana-curve-lab';
      lab.textContent = COST_BUCKETS[i].label;
      col.append(bar, lab);
      curve.append(col);
    }
    wrap.append(curve);
  }
  return wrap;
}

/**
 * 内容指纹直接用共享 contentFp（默认稳定哨兵 fp:err，不再令面板每帧 dirty 空转）。
 * IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建）。
 */

function deckStructureSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  const deck = s.deck;
  const ids: string[] = [];
  if (deck) {
    for (const c of deck.cards) ids.push(c.cardId);
    for (const c of deck.createdCards) ids.push(c.cardId);
    for (const g of deck.sideboards) for (const c of g.cards) ids.push(c.cardId);
    if (deck.mulliganHand) for (const c of deck.mulliganHand) ids.push(c.cardId);
    if (deck.hand) for (const c of deck.hand) ids.push(c.cardId);
    if (deck.secrets) for (const c of deck.secrets) ids.push(c.cardId);
  }
  if (st.showGrave && s.grave?.mine) for (const c of s.grave.mine) ids.push(c.cardId);
  if (st.showEffects && s.effects?.mine) for (const e of s.effects.mine) ids.push(e.cardId);
  if (st.showEffects && s.gameChangers?.mine)
    for (const e of s.gameChangers.mine) ids.push(e.cardId);
  const secretsOnDeck = st.showSecrets && !st.showOpponentPanel;
  if (secretsOnDeck && s.secrets) for (const c of s.secrets.candidates) ids.push(c.cardId);

  return {
    lang: s.lang,
    solo: ui.soloPanel,
    deck: deck
      ? {
          name: deck.name,
          source: deck.source,
          code: deck.code ?? null,
          unknownCount: deck.unknownCount,
          runes: deck.runes ?? null,
          drawOddsUnreliable: deck.drawOddsUnreliable ?? null,
          sideboards: deck.sideboards,
          createdCards: deck.createdCards,
          mulliganHand: deck.mulliganHand ?? null,
          hand: deck.hand ?? null,
          secrets: deck.secrets ?? null,
          // 主列表行的结构面：id/名称/费用/稀有度/品质/初始张数（remaining 走数值指纹）
          cards: deck.cards.map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
          // 抽牌概率区块显隐是结构性的（区块内数值变化由原位 patch 整块换新）
          hasDrawStats: !!(s.game.inGame && deck.totalRemaining > 0 && !deck.drawOddsUnreliable),
          pendingOverflow: !!s.game.pendingOverflow,
          record: deck.record ?? null,
        }
      : null,
    game: {
      inGame: s.game.inGame,
      turn: s.game.turn,
      myTurn: s.game.myTurn,
      gameType: s.game.gameType,
      myClass: s.game.myClass,
      result: s.game.result,
      turnStartedAt: s.game.turnStartedAt,
    },
    secrets: secretsOnDeck ? s.secrets : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.mine ?? null) : null,
    gameChangers: st.showEffects ? (s.gameChangers?.mine ?? null) : null,
    session: st.showSession ? (s.session ?? null) : null,
    board: st.showPlayOrder ? (s.board?.mine ?? null) : null,
    grave: st.showGrave ? { mine: s.grave?.mine ?? null, pools: s.grave?.pools ?? null } : null,
    showTimer: st.showTimer,
    showSecrets: st.showSecrets,
    showOpponentPanel: st.showOpponentPanel,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showGrave: st.showGrave,
    overlayFold: { ...ui.overlayFold },
    metaSample: s.metaStatsSample,
    metaSources: ui.metaSourcesForIds(ids),
    cloudConstructed: s.cloud?.constructed ?? null,
    graveCollapsed: ui.graveMineCollapsed,
    drawCollapsed: drawStatsCollapsed,
    meta: ui.metaForIds(ids),
  };
}

/** 卡组面板数值指纹切片：行序由结构指纹锁定，remaining 按下标对应 */
function deckValueSlice(): unknown {
  const deck = liveState()?.deck;
  if (!deck) return null;
  return {
    r: deck.cards.map((c) => c.remaining),
    total: deck.totalRemaining,
    hand: deck.handSize,
    // 对手生成/衍生物可能牌变化时原位刷新「卡组联动」高亮
    link: liveState()?.opp ? oppCreatedLinkKeys(liveState()!.opp) : [],
  };
}
/** 卡组面板上次数值指纹 */
let lastDeckValueFp = '';

function oppContentSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  const opp = s.opp;
  const archStat =
    opp.archetype && s.cloud?.archetypes
      ? lookupArchetypeStat(opp.archetype.name, s.cloud.archetypes)
      : undefined;

  return {
    lang: s.lang,
    solo: ui.soloPanel,
    opp: {
      klass: opp.klass,
      name: opp.name,
      handSize: opp.handSize,
      deckCount: opp.deckCount,
      played: opp.played,
      summoned: opp.summoned,
      hand: st.showOppHand ? opp.hand : null,
      mulliganCount: opp.mulliganCount,
      deck: st.showOppDeckGuess ? opp.deck : null,
      deckImported: opp.deckImported,
      deckModelReliable: opp.deckModelReliable,
      holdModelReliable: opp.holdModelReliable,
      holdUnknownHand: opp.holdUnknownHand,
      holdPool: opp.holdPool,
      archetype: opp.archetype,
      guess: st.showOppDeckGuess ? opp.guess : null,
      history: opp.history,
    },
    inGame: s.game.inGame,
    gameType: s.game.gameType,
    secrets: st.showSecrets ? s.secrets : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.opp ?? null) : null,
    gameChangers: st.showEffects ? (s.gameChangers?.opp ?? null) : null,
    board: st.showPlayOrder ? (s.board?.opp ?? null) : null,
    grave: st.showGrave ? (s.grave?.opp ?? null) : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppHand: st.showOppHand,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    graveCollapsed: ui.graveOppCollapsed,
    overlayFold: { ...ui.overlayFold },
    archStat: archStat ?? null,
  };
}

/** 卡组面板顶栏 DK 符文色块：血=红 / 霜=蓝 / 邪=绿，各带数量（总计≤3）；非 DK 卡组清空（可见性与 overlayCounters.deckRunesVisible 同口径） */

function renderDeckRunes(deck: DeckVM | null): void {
  const host = document.getElementById('deck-runes');
  if (!host) return;
  host.innerHTML = '';
  const runes = deck?.runes;
  if (!runes || (runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0)) {
    host.removeAttribute('title');
    return;
  }
  host.title = tOr('deck.runes', 'Runes');
  const items: [cls: 'blood' | 'frost' | 'unholy', n: number][] = [
    ['blood', runes.blood],
    ['frost', runes.frost],
    ['unholy', runes.unholy],
  ];
  for (const [cls, n] of items) {
    if (n <= 0) continue;
    const chip = document.createElement('span');
    chip.className = `rune-chip rune-${cls}`;
    chip.textContent = String(n);
    host.append(chip);
  }
}

/** 选秀中显示三选一评分，并隐藏对局面板。返回是否处于选秀。 */
export function renderArenaDraftPanel(): boolean {
  const state = liveState();
  if (!ui.arenaDraftPanel || !state) return false;
  if (ui.soloPanel && ui.soloPanel !== 'arena') return false;
  const offer = state.hs.arenaOffer;
  const drafting = state.hs.scene === 'DRAFT' || !!offer?.cards.length; // arenaDraftActive
  if (!drafting || state.game.inGame) {
    ui.arenaDraftPanel.classList.add('hidden');
    lastFp.arena = '';
    return false;
  }
  ui.deckPanel.classList.add('hidden');
  ui.oppPanel.classList.add('hidden');
  if (ui.bgPanel) ui.bgPanel.classList.add('hidden');
  if (ui.handMarksStrip) ui.handMarksStrip.classList.add('hidden');
  ui.arenaDraftPanel.classList.remove('hidden');
  ui.arenaDraftPanel.style.fontSize = `${Math.round(13 * (state.settings.overlayFontScale ?? 1))}px`;

  const fp = contentFp({
    lang: state.lang,
    offer,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
  });
  if (fp === lastFp.arena) return true;
  lastFp.arena = fp;

  ui.$('#arena-draft-title').textContent = t('overlay.arenaDraft');
  const sub = ui.$('#arena-draft-sub');
  const modeLabel =
    offer?.statsMode === 'normal'
      ? t('arena.mode.normal')
      : offer?.statsMode === 'underground'
        ? t('arena.mode.underground')
        : '';
  const ctxLabel =
    offer?.statsContext && offer.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offer.statsContext.toUpperCase()}`) })
      : offer?.cards.length
        ? t('arena.statsGlobal')
        : '';
  sub.textContent = [modeLabel, ctxLabel].filter(Boolean).join(' · ');
  const body = ui.$('#arena-draft-body');
  body.innerHTML = '';
  if (!offer?.cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state';
    empty.textContent = liveState()!.settings.memoryReaderEnabled
      ? t('arena.offerWaiting')
      : t('overlay.arenaDraftNeedMemory');
    body.append(empty);
    return true;
  }
  for (const p of offer.cards) {
    const row = ui.mkRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.recommended
        ? t('arena.offerRecommended')
        : p.rankScore != null
          ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) })
          : '',
      pct: p.wr != null ? fmt('cloud.wr', { n: Math.round(p.wr) }) : '',
      cardId: p.cardId,
    });
    if (p.wr != null) {
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        pct.classList.add(arenaOfferWrTone(p.wr));
        pct.title = [
          p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
          p.n != null ? fmt('meta.sampleN', { n: p.n }) : '',
          p.playedWr != null
            ? `${t('arena.refPlayedWr')} ${Math.round(p.playedWr)}%${p.playedN != null ? ` (${p.playedN})` : ''}`
            : '',
          p.pickRate != null ? `${t('arena.refPickRate')} ${Math.round(p.pickRate)}%` : '',
          p.pickRateHighWins != null
            ? `${t('arena.refPickRateHigh')} ${Math.round(p.pickRateHighWins)}%`
            : '',
          p.pickRateImpact != null
            ? fmt('arena.offerPickRateImpact', { n: p.pickRateImpact.toFixed(1) })
            : '',
          p.deckImpact != null ? fmt('arena.offerDeckImpact', { n: p.deckImpact.toFixed(1) }) : '',
          p.projectedDeckScore != null
            ? fmt('arena.offerProjected', { n: p.projectedDeckScore.toFixed(1) })
            : '',
          p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
          p.deckAdj ? fmt('arena.offerDeckAdj', { n: p.deckAdj }) : '',
          p.synergies?.length
            ? fmt('arena.offerSynergy', {
                n: p.synergies
                  .map((s) => {
                    const tr = t(`arena.synergy.${s}`);
                    return tr === `arena.synergy.${s}` ? s : tr;
                  })
                  .join(', '),
              })
            : '',
          p.lowData ? t('arena.offerLowData') : '',
        ]
          .filter(Boolean)
          .join(' · ');
      }
    }
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    body.append(row);
  }
  return true;
}

export function renderDeckPanel(): boolean {
  if (!liveState()) return false;
  if (ui.soloPanel && ui.soloPanel !== 'deck') return false;
  // 战棋对局：卡组面板无意义，隐藏（不更新指纹，回来时若 VM 未变可直接复用 DOM）
  if (liveState()!.bg && !ui.soloPanel) {
    // ui.deckPanelHiddenForBg
    ui.deckPanel.classList.add('hidden');
    return false;
  }
  if (!ui.soloPanel) ui.deckPanel.classList.remove('hidden');

  const fp = contentFp(deckStructureSlice());
  const valueFp = contentFp(deckValueSlice());
  if (fp === lastFp.deck) {
    if (valueFp === lastDeckValueFp) return false;
    // 结构未变、仅 remaining/pct/计数数值变：原位 patch，不整面板重建
    // （行高不变，无需 refit/reconcile；patch 失败则落回整建兜底）
    const liveDeck = liveState()?.deck;
    if (liveDeck && patchDeckPanelValues(liveDeck)) {
      lastDeckValueFp = valueFp;
      return false;
    }
  }

  const deck = liveState()!.deck;
  const game = liveState()!.game;

  ui.$('#deck-title').textContent = displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'));
  const subBits: string[] = [];
  if (game.myClass) subBits.push(ui.tEnum('class', game.myClass));
  if (game.formatType) subBits.push(ui.tEnum('ft', game.formatType));
  if (game.coinPlay === 'play') subBits.push(t('overlay.goesFirst'));
  if (game.coinPlay === 'coin') subBits.push(t('overlay.goesSecond'));
  if (deck?.record) {
    subBits.push(
      fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
    );
  }
  ui.$('#deck-sub').textContent = subBits.join(' · ');
  renderDeckRunes(deck);

  const turnLine = ui.$('#turn-line');
  turnLine.innerHTML = '';
  if (game.result) {
    turnLine.append(document.createTextNode(ui.tEnum('result', game.result)));
    turnLine.className = 'panel-turn ' + (game.result === 'WON' ? 'my-turn' : '');
  } else if (game.inGame && game.turn > 0) {
    turnLine.append(
      document.createTextNode(
        `${fmt('overlay.turn', { n: Math.ceil(game.turn / 2) })} · ${
          game.myTurn ? t('overlay.myTurn') : t('overlay.oppTurn')
        }`,
      ),
    );
    turnLine.className = 'panel-turn' + (game.myTurn ? ' my-turn' : '');
  } else {
    turnLine.className = 'panel-turn';
  }
  if (
    liveState()!.settings.showTimer &&
    game.inGame &&
    (game.turnStartedAt || game.matchStartedAt)
  ) {
    // turnElapsedShouldShow / matchStartedAt
    const elapsed = document.createElement('span');
    elapsed.id = 'turn-elapsed';
    turnLine.append(elapsed);
    ui.updateTurnElapsed();
    ui.ensureTurnElapsedTimer();
  }
  const body = ui.$('#deck-body');
  // 重建会瞬时清空 body 使滚动位置钳到 0：重建前记录、各出口恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）；各出口清空
  deckTiles.reset();
  ui.setActiveTileLoader(deckTiles);

  if (game.unsupportedMode) {
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t(`overlay.unsupported.${game.unsupportedMode}`);
    body.append(warn);
  }
  if (game.inGame && game.pendingOverflow) {
    // pendingOverflowShouldShow
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t('overlay.pendingOverflow');
    body.append(warn);
  }
  if (deck?.drawOddsUnreliable) {
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t('overlay.drawOddsUnreliable');
    body.append(warn);
  }

  const mull = ui.mulliganSection();
  if (mull) body.append(mull);
  const handNow = ui.currentHandSection();
  if (handNow) body.append(handNow);
  const mineSecrets = ui.mySecretsSection();
  if (mineSecrets) body.append(mineSecrets);
  const disc = ui.discoverSection();
  if (disc) body.append(disc);
  const session = liveState()?.session;
  if (liveState()?.settings.showSession && session) {
    const recap = document.createElement('div');
    recap.className = 'sep session-recap';
    const bits = [
      fmt('session.today', { w: session.wins, l: session.losses }),
      session.bgAvgPlace != null ? fmt('session.bgAvg', { n: session.bgAvgPlace }) : '',
      session.bgTop1 != null ? fmt('session.bgTop1', { n: session.bgTop1 }) : '',
      session.bgTop4 != null ? fmt('session.bgTop4', { n: session.bgTop4 }) : '',
      session.bgRatingDelta != null
        ? fmt('session.bgRating', {
            n: `${session.bgRatingDelta > 0 ? '+' : ''}${session.bgRatingDelta}`,
          })
        : '',
    ].filter(Boolean);
    recap.textContent = bits.join(' · ');
    body.append(recap);
  }

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (liveState()?.settings.showSecrets && !liveState()?.settings.showOpponentPanel) {
    // secretsFallbackToDeck
    const sec = ui.secretSection();
    if (sec) body.append(sec);
  }

  if (liveState()!.settings.showEffects) {
    const gcMine = ui.gameChangersSection('mine');
    if (gcMine) body.append(gcMine);
    const fxMine = ui.effectsSection('mine');
    if (fxMine) body.append(fxMine);
  }
  if (liveState()!.settings.showPlayOrder) {
    const po = ui.playOrderSection('mine');
    if (po) body.append(po);
  }

  if (!deck || deck.cards.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.noDeck');
    body.append(ph);
    if (liveState()!.settings.showGrave) {
      const gEmpty = ui.graveSection('mine');
      if (gEmpty) body.append(gEmpty);
    }
    const footEmpty = ui.$('#deck-footer');
    footEmpty.innerHTML = '';
    if (liveState()!.settings.showTimer) ui.fillFooterThink(footEmpty);
    ui.setActiveTileLoader(null);
    restoreScrollTop(body, prevScroll);
    lastFp.deck = fp;
    lastDeckValueFp = valueFp;
    return true;
  }

  const stats = drawStatsSection(deck);
  if (stats) body.append(stats);

  const N = deck.totalRemaining;
  // 调度阶段：对局中且回合 ≤1（换牌/起手揭示期）
  const mullPhase = !!(liveState()!.game.inGame && liveState()!.game.turn <= 1);
  const linkKeys = oppCreatedLinkKeys(liveState()!.opp);
  for (const c of deck.cards) {
    const { pct, pctTitle } = deckRowPct(c, N);
    const meta = metaOf(c.cardId);
    const keepSource = metaSourceOf(c.cardId, 'mullKeep');
    let mullKeepBadge: string | undefined;
    let mullKeepTitle: string | undefined;
    let mullKeepTone: 'high' | 'mid' | 'low' | undefined;
    if (mullPhase && meta?.mullKeep != null) {
      const k = meta.mullKeep;
      mullKeepBadge = `${metaNum(k)}%`;
      mullKeepTitle =
        fmt('meta.keep', {
          mullKeep: metaNum(k),
          mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
        }) +
        metaSampleSuffix(keepSource) +
        (meta.mullKeepN ? ` · ${fmt('meta.sampleN', { n: meta.mullKeepN })}` : '');
      // 可信时走 overlayCounters.mullKeepTone（≥55/≤45）；演示或聚合压成 mid
      mullKeepTone =
        liveState()!.metaStatsSample ||
        (keepSource === 'cloud' &&
          (liveState()!.cloud?.constructed?.aggregate || meta.mullKeepReliable !== true))
          ? 'mid'
          : k >= 55
            ? 'high'
            : k <= 45
              ? 'low'
              : 'mid';
    }
    const rowEl = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: `×${c.remaining}`,
      pct,
      pctTitle,
      cardId: c.cardId,
      rarity: c.rarity,
      depleted: c.remaining === 0,
      premium: c.premium,
      mullKeepBadge,
      mullKeepTitle,
      mullKeepTone,
    });
    // 主列表行标记：数值指纹变化时按此定位做原位 patch（区别于备牌/衍生/墓地行）
    rowEl.dataset.deckMain = '1';
    if (c.remaining > 0 && cardLinkedToOpp(c.cardId, linkKeys)) {
      rowEl.classList.add('linked');
      rowEl.title = rowEl.title ? `${t('overlay.linked')} · ${rowEl.title}` : t('overlay.linked');
    }
    body.append(rowEl);
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    body.append(sep);
    for (const c of g.cards) {
      body.append(
        ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.remaining}`,
          cardId: c.cardId,
          rarity: c.rarity,
        }),
      );
    }
  }
  if (deck.createdCards.length || deck.unknownCount > 0) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.created');
    body.append(sep);
    for (const c of deck.createdCards) {
      body.append(ui.mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
    if (deck.unknownCount > 0) body.append(ui.unknownRow(deck.unknownCount));
  }
  if (liveState()!.settings.showGrave) {
    const g = ui.graveSection('mine');
    if (g) body.append(g);
  }
  renderDeckFooter(deck);
  ui.setActiveTileLoader(null);
  restoreScrollTop(body, prevScroll);
  lastFp.deck = fp;
  lastDeckValueFp = valueFp;
  return true;
}

/** 卡组行 pct 列与悬停提示（整建与原位 patch 共用，保证两条路径输出一致） */
function deckRowPct(c: CardVM, N: number): { pct: string; pctTitle?: string } {
  const inGame = !!liveState()?.game.inGame;
  const oddsOk = inGame && !liveState()?.deck?.drawOddsUnreliable; // drawOddsColumnVisible
  // 顶牌概率用实时牌库张数 N（含未知/获得牌），不用「仅列表 remaining 之和」
  const pct = oddsOk && c.remaining > 0 && N > 0 ? `${Math.round((c.remaining / N) * 100)}%` : '';
  let pctTitle = oddsOk && c.remaining > 0 && N > 0 ? drawCumHint(N, c.remaining) : undefined;
  const meta = metaOf(c.cardId);
  const wrSource = metaSourceOf(c.cardId, 'wr');
  if (meta?.wr != null) {
    const wrHint =
      fmt('meta.wr', { wr: metaNum(meta.wr) }) +
      metaSampleSuffix(wrSource) +
      (meta.wrN ? ` · ${fmt('meta.sampleN', { n: meta.wrN })}` : '');
    pctTitle = pctTitle ? `${pctTitle}\n${wrHint}` : wrHint;
  }
  return { pct, pctTitle };
}

/** 卡组面板底栏（整建与原位 patch 共用） */
function renderDeckFooter(deck: DeckVM): void {
  const foot = ui.$('#deck-footer');
  foot.innerHTML = '';
  const row = document.createElement('div');
  row.style.display = 'flex';
  row.style.justifyContent = 'space-between';
  row.style.width = '100%';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.deck')} ${deck.totalRemaining}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.hand')} ${deck.handSize}`;
  row.append(left, right);
  foot.append(row);
  if (liveState()?.settings.showTimer) ui.fillFooterThink(foot);
}

/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted、抽牌概率区块与底栏计数。
 * DOM 与 VM 对不上（防御性兜底）时返回 false，调用方落回整面板重建。
 */
export function patchDeckPanelValues(deck: DeckVM): boolean {
  // 空卡组走占位分支（底栏为空），与主列表路径结构不同：交回整建处理
  if (deck.cards.length === 0) return false;
  const body = ui.$('#deck-body');
  const rows = body.querySelectorAll<HTMLElement>('.row[data-deck-main]');
  if (rows.length !== deck.cards.length) return false;
  const N = deck.totalRemaining;
  for (let i = 0; i < deck.cards.length; i++) {
    const c = deck.cards[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    const pctEl = row.querySelector<HTMLElement>('.pct');
    if (!cnt || !pctEl) return false;
    cnt.textContent = `×${c.remaining}`;
    const { pct, pctTitle } = deckRowPct(c, N);
    pctEl.textContent = pct;
    if (pctTitle) pctEl.title = pctTitle;
    else pctEl.removeAttribute('title');
    row.classList.toggle('depleted', c.remaining === 0);
    const linkKeys = liveState()?.opp ? oppCreatedLinkKeys(liveState()!.opp) : [];
    const linked = c.remaining > 0 && cardLinkedToOpp(c.cardId, linkKeys);
    row.classList.toggle('linked', linked);
  }
  // 抽牌概率区块依赖 remaining 分布：整块原位换新（元素结构固定，高度不变）。
  // 显隐翻转属结构指纹（hasDrawStats），此处新旧必然同侧。
  const oldStats = body.querySelector<HTMLElement>('.draw-stats-block');
  if (oldStats) {
    const fresh = drawStatsSection(deck);
    if (fresh) oldStats.replaceWith(fresh);
  }
  renderDeckFooter(deck);
  return true;
}

/** 构造一个对手手牌标记 chip（面板内与顶部标记条共用） */

function buildHandChip(c: OppHandCardVM): HTMLElement {
  // 卡图 URL 与 overlayCounters.hsArtTileUrl 同口径
  const tileBg = (cardId: string) =>
    `linear-gradient(rgba(10,8,20,.5),rgba(10,8,20,.5)), url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(cardId)}.png)`;
  const chip = document.createElement('div');
  chip.className = 'hand-chip';
  if (c.origin === 'created') chip.classList.add('origin-created');
  else if (c.origin === 'start') chip.classList.add('origin-start');
  // 与 overlayCounters.handChipDerived 同口径：生成入手或带创建者的抽到复制
  const derived = c.origin === 'created' || !!c.creatorCardId;
  if (derived) {
    chip.classList.add('derived');
    chip.title = fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId ?? '?' });
  }
  if (c.pos != null && c.pos > 0) {
    // handChipSlotLabel
    chip.dataset.slot = String(c.pos);
    const slot = fmt('overlay.oppHandSlot', { n: c.pos });
    chip.title = chip.title ? `${slot} · ${chip.title}` : slot;
  }
  if (c.turnsInHand && c.turnsInHand > 0) {
    const held = fmt('overlay.turnsInHand', { n: c.turnsInHand });
    chip.title = chip.title ? `${held} · ${chip.title}` : held;
  }
  if (c.forged) {
    chip.classList.add('forged');
    const tag = t('overlay.forged');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.stolen) {
    chip.classList.add('stolen');
    const tag = t('overlay.stolen');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.gift) {
    chip.classList.add('gift');
    const tag = t('overlay.gift');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.poolKey) {
    chip.classList.add('pool');
    const tag = tOr(`pool.${c.poolKey}`, c.poolKey);
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.buffs?.length) {
    chip.classList.add('buffed');
    const tag = c.buffs.map((b) => b.name).join(' · ');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.possibleCards?.length) {
    chip.dataset.possiblePool = '1';
    chip.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
    chip.dataset.possibleJson = JSON.stringify(c.possibleCards);
    const pool = fmt('overlay.possibleCount', { n: c.possibleCards.length });
    chip.title = chip.title ? `${pool} · ${chip.title}` : pool;
  }
  if (c.markers?.length) {
    const labels = c.markers.map((m) => t(`marker.${m}`)).join(' ');
    chip.title = chip.title ? `${labels} · ${chip.title}` : labels;
  }
  const deckKeys = remainingDeckLinkKeys(liveState()?.deck?.cards);
  if (chipLinkedToDeck(c, deckKeys)) {
    chip.classList.add('linked');
    const tag = t('overlay.linked');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  let label: string;
  if (c.cardId) {
    chip.classList.add('known');
    const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
    chip.title = chip.title ? `${own} · ${chip.title}` : own;
    chip.dataset.cardId = c.cardId;
    label = String(c.cost ?? '?');
    chip.style.backgroundImage = tileBg(c.cardId);
  } else if (derived) {
    // 未知生成牌：✦ + 可能张数；悬停展示创建者大图与可能牌池
    const n = c.possibleCards?.length ?? 0;
    label = n > 0 ? `✦${n}` : '✦';
    if (c.creatorCardId && !chip.dataset.cardId) {
      chip.style.backgroundImage = tileBg(c.creatorCardId);
      chip.dataset.cardId = c.creatorCardId;
      chip.dataset.possiblePool = '1';
    }
  } else {
    label = String(Math.ceil(c.turn / 2)); // handChipTurnLabel / bgRound
  }
  const main = document.createElement('span');
  main.className = 'chip-label';
  main.textContent = label;
  chip.append(main);
  const markBits: string[] = [];
  if (c.markers?.length) markBits.push(...c.markers.map((m) => t(`marker.${m}`)));
  if (c.poolKey) markBits.push(tOr(`pool.${c.poolKey}`, c.poolKey));
  if (c.buffs?.length) markBits.push(fmt('overlay.handBuffs', { n: c.buffs.length }));
  if (markBits.length) {
    const marks = document.createElement('span');
    marks.className = 'chip-marks';
    marks.textContent = markBits.join('');
    chip.append(marks);
  }
  return chip;
}

/** 游戏画面顶部的对手手牌标记条：按实际手牌左右顺序（ZONE_POSITION）逐张对应 */
export function renderHandMarks(): boolean {
  const strip = ui.handMarksStrip;
  if (!strip || !liveState()) return false;
  // chips 写进独立子容器，拖动手柄常驻不被重建
  const chipsHost = document.getElementById('hand-marks-chips') ?? strip;
  const s = liveState()!.settings;
  const hand = liveState()!.opp.hand ?? [];
  const show =
    !ui.soloPanel &&
    s.overlayEnabled &&
    s.showOppHandMarks &&
    liveState()!.game.inGame &&
    hand.length > 0; // handMarksShouldShow
  strip.classList.toggle('hidden', !show);
  if (!show) {
    if (chipsHost.childElementCount) chipsHost.innerHTML = '';
    lastFp.hand = '';
    return false;
  }
  const fp = contentFp({
    lang: liveState()!.lang,
    hand,
    inGame: liveState()!.game.inGame,
    overlayEnabled: s.overlayEnabled,
    showOppHandMarks: s.showOppHandMarks,
    deckLink: remainingDeckLinkKeys(liveState()!.deck?.cards),
  });
  const skipped = fp === lastFp.hand;
  if (!skipped) {
    chipsHost.innerHTML = '';
    for (const c of hand) chipsHost.append(buildHandChip(c));
    const handle = document.getElementById('hand-marks-handle');
    if (handle) handle.title = tOr('overlay.dragHandle', '');
    lastFp.hand = fp;
  }
  // 位置/缩放每次都应用（开销小）；默认顶部中央对准对手手牌扇形
  const w = strip.offsetWidth || hand.length * 30;
  ui.positionPanel(
    strip,
    s.overlayPosHandMarks ?? { x: -1, y: -1 },
    Math.max(0, (innerWidth - w) / 2),
    6,
  ); // handMarksDefaultX
  strip.style.transform = `scale(${s.overlayScale})`;
  return !skipped;
}

/** 遮罩贴片定位：位置为屏幕比例（0–1），-1 用默认；夹紧到视口内 */

export function renderOppPanel(): boolean {
  if (!liveState()) return false;
  const s = liveState()!.settings;
  const opp = liveState()!.opp;
  // 独立对手窗口始终显示本面板；全屏模式仍尊重 showOpponentPanel
  if (ui.soloPanel === 'opp') {
    ui.oppPanel.classList.remove('hidden');
  } else if (ui.soloPanel) {
    return false;
  } else {
    ui.oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return false;
  }

  const fp = contentFp(oppContentSlice());
  if (fp === lastFp.opp) return false;

  ui.$('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? ui.tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : ''; // battleTagNick
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = fmtOr('overlay.archetypeCount', '{label} ({n})', {
      label: fmt('overlay.archetype', { name: opp.archetype.name }),
      n: opp.archetype.matchedCount,
    });
    parts.push(label);
  }
  if (opp.history) {
    parts.push(
      fmtOr('overlay.rematchBadge', '⚔ {text}', {
        text: fmt('overlay.rematch', { w: opp.history.wins, l: opp.history.losses }),
      }),
    );
  }
  const oppSub = ui.$('#opp-sub');
  const subText = parts.join(' · ');
  oppSub.textContent = subText;
  // 副标题窄时省略号截断：完整信息（职业+昵称+疑似套路+历史战绩）常驻 title；
  // 云端原型环境胜率有数据时追加一行（按英文 slug / 本地名双向尝试）
  let subTitle = subText;
  const archetypes = liveState()?.cloud?.archetypes;
  if (opp.archetype && archetypes) {
    const stat = lookupArchetypeStat(opp.archetype.name, archetypes);
    if (stat) {
      const wrLine = fmt('cloud.archetypeWrSample', {
        wr: stat.wr.toFixed(1),
        n: stat.n,
      });
      subTitle = subTitle ? `${subTitle}\n${wrLine}` : wrLine;
      const source = liveState()?.cloud?.constructed;
      if (source) {
        subTitle += `\n${fmt('cloud.slice', {
          source: source.source,
          format: source.format,
          rank: source.rank,
          time: source.time,
        })}`;
      }
    }
  }
  if (subTitle) oppSub.title = subTitle;
  else oppSub.removeAttribute('title');

  const body = ui.$('#opp-body');
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）
  oppTiles.reset();
  ui.setActiveTileLoader(oppTiles);

  if (s.showSecrets) {
    const sec = ui.secretSection();
    if (sec) body.append(sec);
  }

  if (s.showEffects) {
    const gcOpp = ui.gameChangersSection('opp');
    if (gcOpp) body.append(gcOpp);
    const fxOpp = ui.effectsSection('opp');
    if (fxOpp) body.append(fxOpp);
  }
  if (s.showPlayOrder) {
    const po = ui.playOrderSection('opp');
    if (po) body.append(po);
  }

  // 对手手牌 chips（在「已使用的牌」之前）
  const hand = opp.hand ?? [];
  if (s.showOppHand && (hand.length > 0 || opp.mulliganCount > 0)) {
    // oppHandSectionVisible
    const head = document.createElement('div');
    head.className = 'sep hand-head';
    const title = document.createElement('span');
    title.textContent = fmt('overlay.oppHand', { n: hand.length });
    head.append(title);
    // 生成/衍生牌计数徽章（含带创建者标记的抽到复制）
    const createdN = hand.filter((c) => c.origin === 'created' || c.creatorCardId).length; // oppCreatedHandCount
    if (createdN > 0) {
      const cr = document.createElement('span');
      cr.className = 'hand-created-count';
      cr.textContent = fmt('overlay.oppCreatedCount', { n: createdN });
      head.append(cr);
    }
    if (opp.mulliganCount > 0) {
      const mul = document.createElement('span');
      mul.className = 'hand-mulligan';
      mul.textContent = fmt('overlay.oppMulligan', { n: opp.mulliganCount });
      head.append(mul);
    }
    body.append(head);

    if (hand.length > 0) {
      const chips = document.createElement('div');
      chips.className = 'hand-chips';
      for (const c of hand) chips.append(buildHandChip(c));
      body.append(chips);
    }
  }

  if (s.showOppDeckGuess && (opp.deckImported || (opp.guess?.length ?? 0) > 0)) {
    // oppDeckGuessVisible
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    if (opp.archetype?.confidence != null) {
      sep.title = fmt('overlay.archetypeConfidence', {
        n: Math.round(opp.archetype.confidence * 100),
      });
    }
    if (opp.deckImported && !opp.deckModelReliable)
      sep.title = t('overlay.oppDrawChanceUnreliable');
    body.append(sep);
    if (opp.guess?.length && !opp.deckImported) {
      for (const g of opp.guess) {
        const row = ui.mkRow({
          cost: g.cost,
          name: g.name,
          right: g.seen ? t('overlay.guessSeen') : t('overlay.guessUnseen'),
          cardId: g.cardId,
          depleted: g.seen,
        });
        body.append(row);
      }
    }
    if (opp.deckImported && !opp.deckModelReliable) {
      const warning = document.createElement('div');
      warning.className = 'placeholder';
      warning.textContent = t('overlay.oppDrawChanceUnreliable');
      body.append(warning);
    }
    if (opp.deckImported) {
      const holdOf = (c: CardVM) => (opp.holdModelReliable ? c.holdChance : undefined);
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const inHand = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) === 100);
      const gone = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) !== 100);
      for (const c of [...alive, ...inHand, ...gone]) {
        const drawChance =
          opp.deckModelReliable && opp.deckCount > 0 && c.remaining > 0
            ? Math.min(100, Math.round((c.remaining / opp.deckCount) * 100))
            : 0; // oppDeckDrawPct
        const holdChance = holdOf(c);
        // 格子只放一种含义（与 overlayPolicy.oppDeckRowPctKind 一致）：有剩余显示下一抽，已揭示在手用短标记，持有%只进 tooltip
        const pct =
          c.remaining > 0 && opp.deckModelReliable
            ? `${drawChance}%`
            : c.remaining === 0 && holdChance === 100
              ? t('overlay.oppHoldInHandShort')
              : '';
        let pctTitle: string | undefined;
        if (opp.deckModelReliable && c.remaining > 0 && holdChance != null) {
          pctTitle = fmt('overlay.oppDrawHoldChance', {
            draw: drawChance,
            count: opp.deckCount,
            hold: holdChance,
          });
        } else if (opp.deckModelReliable && c.remaining > 0) {
          pctTitle = fmt('overlay.oppDrawChance', { n: drawChance, count: opp.deckCount });
        } else if (holdChance === 100 && c.remaining === 0) {
          pctTitle = t('overlay.oppHoldChanceKnown');
        } else if (holdChance != null) {
          pctTitle = fmt('overlay.oppHoldChance', {
            n: holdChance,
            hand: opp.holdUnknownHand,
            pool: opp.holdPool,
          });
        }
        body.append(
          ui.mkRow({
            cost: c.cost,
            name: c.name,
            right: opp.deckModelReliable
              ? `×${c.remaining}`
              : c.remaining > 0
                ? `≤${c.remaining}`
                : '',
            cardId: c.cardId,
            rarity: c.rarity,
            depleted: opp.deckModelReliable && c.remaining === 0 && holdChance !== 100,
            pct,
            pctTitle,
          }),
        );
      }
    }
  }

  if (opp.played.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.played') + ' —';
    body.append(ph);
  } else {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.played');
    body.append(sep);
    for (const c of opp.played) {
      body.append(
        ui.mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.count}`,
          cardId: c.cardId,
          premium: c.premium,
        }),
      );
    }
  }
  // 衍生/召唤进场的牌（非从手牌打出）：token、复活、从牌库拉出
  if (opp.summoned.length) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppSummoned');
    body.append(sep);
    for (const c of opp.summoned) {
      const marks = (c.markers ?? []).map((m) => t(`marker.${m}`)).join('');
      const right = [c.gift ? t('overlay.gift') : '', marks, `×${c.count}`]
        .filter(Boolean)
        .join(' ');
      const row = ui.mkRow({ cost: c.cost, name: c.name, right, cardId: c.cardId });
      if (c.possibleCards?.length) {
        row.dataset.possiblePool = '1';
        row.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
        row.dataset.possibleJson = JSON.stringify(c.possibleCards);
      }
      if (c.gift) row.classList.add('gift');
      const bits = [
        c.creatorName ? fmt('overlay.createdBy', { name: c.creatorName }) : '',
        marks,
      ].filter(Boolean);
      if (bits.length) row.title = bits.join(' · ');
      body.append(row);
    }
  }
  if (s.showGrave) {
    const gOpp = ui.graveSection('opp');
    if (gOpp) body.append(gOpp);
  }
  ui.$('#opp-footer').innerHTML = '';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.hand')} ${opp.handSize}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.deck')} ${opp.deckCount}`;
  ui.$('#opp-footer').append(left, right);
  ui.setActiveTileLoader(null);
  restoreScrollTop(body, prevScroll);
  lastFp.opp = fp;
  return true;
}
