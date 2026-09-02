/**
 * 主窗竞技场页。
 */
import { currentState } from './shared/context.js';
import { t, fmt, tOr, fmtOr } from './shared/i18n.js';
import { getMatchesCache } from './appMatches.js';
import { mkCurveChart } from './appDeckLib.js';
import { contentFp as contentFpWith } from './shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader, type TileLazyLoader } from './shared/dom.js';
import { tEnum, fmtTime, wrTone } from './shared/format.js';
import type { CardRowOpts } from './shared/cardRow.js';

export interface AppArenaHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  mkDeckRow(opts: CardRowOpts): HTMLElement;
  setActiveTileLoader(loader: TileLazyLoader | null): void;
  reconcileMainCardPop(): void;
}

let ui: AppArenaHost;
let lastArenaFp = '';
const arenaTiles = makeTileLazyLoader();

export function initAppArena(h: AppArenaHost): void {
  ui = h;
}

export function isArenaLoaded(): boolean {
  return arenaLoaded;
}

function liveState(): AppState | null {
  return currentState();
}

function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}

let arenaCache: ArenaRunVM[] = [];
let arenaKey = '';
let arenaLoaded = false;
let arenaRefetchTimer: number | null = null;
/** 竞技场列表折叠：默认只渲染前 50 条，点「显示更多」后展开 */
let arenaShowAll = false;
const ARENA_LIST_LIMIT = 50; // 与 arenaPickScore.ARENA_LIST_LIMIT 同口径
/** 高胜率参考区块折叠（内存即可；render 重建时保留） */
let arenaRefCollapsed = false;

/** 竞技场缓存拉取版本号 */
let arenaRev = 0;

/* ---------- 竞技场页 ---------- */
/** 展示张数：有权威 deck 用 deck 合计（Firestone DeckList），否则用 picks。 */
function arenaRunDisplayCount(run: {
  picks: readonly unknown[];
  deck?: readonly { count: number }[];
}): number {
  const deckSum = (run.deck ?? []).reduce((n, d) => n + Math.max(0, d.count), 0);
  return deckSum > 0 ? deckSum : run.picks.length;
}

/** 已选牌费用汇总为 0–7+ 八档（与 deckAnalysis.picksToCurve 同口径） */
function picksToCurve(picks: { cost: number }[]): number[] {
  const curve = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const p of picks) {
    const c = Number(p.cost);
    const bucket = !Number.isFinite(c) || c < 0 ? 0 : Math.min(7, Math.floor(c));
    curve[bucket]++;
  }
  return curve;
}

/** 参考副标题职业：与 arenaPickScore.arenaRefKlass 同口径，全中立走 arena.refNeutral */
function arenaRefKlassLabel(run: ArenaRunVM): string {
  const found = (run.refCards ?? []).find((c) => c.klass && c.klass !== 'NEUTRAL');
  return found ? tEnum('class', found.klass) : t('arena.refNeutral');
}

/** 进行中 run：已选计数 + 法力曲线 */
function mkArenaDraftMeta(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-draft-meta';
  const picked = document.createElement('div');
  picked.className = 'arena-picked';
  const modeLabel =
    run.statsMode === 'underground'
      ? tOr('arena.mode.underground', 'Underground')
      : run.statsMode === 'normal'
        ? tOr('arena.mode.normal', 'Arena')
        : '';
  const pickedN = arenaRunDisplayCount(run);
  picked.textContent = modeLabel
    ? `${fmt('arena.picked', { n: pickedN })} · ${modeLabel}`
    : fmt('arena.picked', { n: pickedN });
  const modeWrap = document.createElement('label');
  modeWrap.className = 'arena-mode-wrap';
  const modeLab = document.createElement('span');
  modeLab.className = 'arena-mode-label';
  modeLab.textContent = t('arena.mode.choose');
  const mode = document.createElement('select');
  mode.className = 'arena-mode-select';
  mode.title = t('arena.mode.choose');
  mode.setAttribute('aria-label', t('arena.mode.choose'));
  for (const [value, label] of [
    ['normal', t('arena.mode.normal')],
    ['underground', t('arena.mode.underground')],
  ] as const) {
    const option = document.createElement('option');
    option.value = value;
    option.textContent = label;
    option.selected = (run.mode ?? '') === value;
    mode.append(option);
  }
  // 尚未选择时用占位项，选中后不再显示空值以免下拉白字难辨
  if (!run.mode) {
    const ph = document.createElement('option');
    ph.value = '';
    ph.textContent = t('arena.mode.choose');
    ph.selected = true;
    ph.disabled = true;
    mode.prepend(ph);
  }
  modeWrap.append(modeLab, mode);
  mode.addEventListener('change', async () => {
    const selected = mode.value;
    if (selected !== 'normal' && selected !== 'underground') return;
    const previous = run.mode ?? '';
    mode.disabled = true;
    try {
      const changed = await ui.api.setArenaMode(run.id, selected);
      if (!changed) mode.value = previous;
      else scheduleArenaRefetch();
    } catch {
      mode.value = previous;
    } finally {
      mode.disabled = false;
    }
  });
  const chart = mkCurveChart(picksToCurve(run.picks), 'arena.curveTitle');
  chart.classList.add('arena-curve');
  wrap.append(picked, modeWrap, chart);
  return wrap;
}

/** 与 arenaPickScore.arenaOfferPreferLive 同口径：直播三选一优先于 run 快照 */
function currentArenaOffer(run: ArenaRunVM): ArenaOfferVM | undefined {
  return liveState()?.hs.arenaOffer ?? run.offer;
}

function mkArenaOfferPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-offer';
  const title = document.createElement('div');
  title.className = 'arena-offer-title';
  const offerHead = currentArenaOffer(run);
  const ctxLabel =
    offerHead?.statsContext && offerHead.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offerHead.statsContext.toUpperCase()}`) })
      : offerHead?.cards.length
        ? t('arena.statsGlobal')
        : '';
  title.textContent = ctxLabel ? `${t('arena.offerTitle')} · ${ctxLabel}` : t('arena.offerTitle');
  wrap.append(title);

  const offer = currentArenaOffer(run);
  if (!offer?.cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state empty-state-inline';
    if (!liveState()?.settings.memoryReaderEnabled) empty.textContent = t('arena.offerNeedMemory');
    else if (!liveState()?.settings.cloudStatsEnabled)
      empty.textContent = t('arena.offerNeedCloud');
    else empty.textContent = t('arena.offerWaiting');
    wrap.append(empty);
    return wrap;
  }

  const list = document.createElement('div');
  list.className = 'deck-list arena-picks arena-offer-list';
  for (const p of offer.cards) {
    let pct = '';
    let pctClass = '';
    if (p.wr != null && Number.isFinite(p.wr)) {
      pct = fmt('cloud.wr', { n: Math.round(p.wr) });
      pctClass = wrTone(p.wr);
    }
    const row = ui.mkDeckRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.recommended
        ? t('arena.offerRecommended')
        : p.rankScore != null
          ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) })
          : '',
      pct,
      pctClass,
      cardId: p.cardId,
    });
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    const pctEl = row.querySelector('.pct') as HTMLElement | null;
    if (pctEl && p.wr != null) {
      const source = p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr');
      const bits = [
        source,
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
      ].filter(Boolean);
      pctEl.title = bits.join(' · ');
    }
    if (p.pickRate != null && Number.isFinite(p.pickRate)) {
      const pr = document.createElement('span');
      pr.className = 'arena-ref-pr';
      pr.textContent = `${Math.round(p.pickRate)}%`;
      pr.title = t('arena.refPickRate');
      row.append(pr);
    }
    list.append(row);
  }
  wrap.append(list);
  if (!offer.cards.some((c) => c.wr != null) && !liveState()?.settings.cloudStatsEnabled) {
    const hint = document.createElement('p');
    hint.className = 'empty-state empty-state-inline';
    hint.textContent = t('arena.offerNeedCloud');
    wrap.append(hint);
  }
  return wrap;
}

/** 进行中 run：可折叠高胜率选牌参考 */
function mkArenaRefPanel(run: ArenaRunVM): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'arena-ref' + (arenaRefCollapsed ? ' collapsed' : '');

  const head = document.createElement('button');
  head.type = 'button';
  head.className = 'arena-ref-head';
  const title = document.createElement('span');
  title.className = 'arena-ref-title';
  title.textContent = `${arenaRefCollapsed ? '▸' : '▾'} ${t('arena.refTitle')}`;
  const sub = document.createElement('span');
  sub.className = 'arena-ref-sub';
  const statsMode =
    run.statsMode === 'underground'
      ? tOr('arena.mode.underground', 'Underground')
      : tOr('arena.mode.normal', 'Arena');
  sub.textContent = run.refCards?.length
    ? `${fmt('arena.refSub', { klass: arenaRefKlassLabel(run) })} · ${statsMode}`
    : t('arena.refUnavailable');
  head.append(title, sub);
  head.addEventListener('click', () => {
    arenaRefCollapsed = !arenaRefCollapsed;
    renderArena();
  });
  wrap.append(head);

  const body = document.createElement('div');
  body.className = 'arena-ref-body';
  const cards = run.refCards;
  if (!cards || !cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state empty-state-inline';
    empty.textContent = t('arena.refEmpty');
    body.append(empty);
  } else {
    const list = document.createElement('div');
    list.className = 'deck-list arena-picks arena-ref-list';
    for (const p of cards) {
      const row = ui.mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        right: '',
        pct: fmt('cloud.wr', { n: Math.round(p.wr) }),
        pctClass: wrTone(p.wr),
        cardId: p.cardId,
      });
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        const source = p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr');
        const samples = [
          p.n > 0 && Number.isFinite(p.n) ? fmt('meta.sampleN', { n: p.n }) : '',
          p.offeredN > 0 && Number.isFinite(p.offeredN)
            ? fmt('arena.offeredN', { n: p.offeredN })
            : '',
        ].filter(Boolean);
        pct.title = [source, ...samples].join(' · ');
      }
      if (p.pickRate != null && Number.isFinite(p.pickRate)) {
        const pr = document.createElement('span');
        pr.className = 'arena-ref-pr';
        pr.textContent = `${Math.round(p.pickRate)}%`;
        pr.title = t('arena.refPickRate');
        row.append(pr);
      }
      list.append(row);
    }
    body.append(list);
  }
  wrap.append(body);
  return wrap;
}

/** 与 main arenaSeasonStartTs 同口径：有补丁日用补丁日，否则近 30 天。 */
function arenaSeasonFromRuns(
  runs: ArenaRunVM[],
  startTs?: number,
): NonNullable<AppState['hs']['arenaSeason']> | undefined {
  const now = Date.now();
  const start =
    startTs != null && Number.isFinite(startTs) && startTs > 0 && startTs <= now
      ? startTs
      : now - 30 * 24 * 60 * 60 * 1000;
  let games = 0;
  let wins = 0;
  let losses = 0;
  let winSum = 0;
  let done = 0;
  let scoreSum = 0;
  let scoreN = 0;
  let highWins = 0;
  for (const run of runs) {
    if (run.startTs < start) continue;
    games++;
    wins += Math.max(0, run.wins);
    losses += Math.max(0, run.losses);
    if (run.done) {
      done++;
      winSum += Math.max(0, run.wins);
    }
    if (run.score != null && Number.isFinite(run.score)) {
      scoreSum += run.score;
      scoreN++;
    }
    if (run.wins >= 10) highWins++;
  }
  if (games === 0) return undefined;
  const out: NonNullable<AppState['hs']['arenaSeason']> = {
    games,
    wins,
    losses,
    highWins,
    startTs: start,
  };
  if (done > 0) out.avgWins = Math.round((winSum / done) * 10) / 10;
  if (scoreN > 0) out.avgScore = Math.round((scoreSum / scoreN) * 10) / 10;
  return out;
}

export function renderArena(): void {
  const state = liveState();
  if (!state) return;
  const fp = contentFp({
    lang: state.lang,
    rev: arenaRev,
    showAll: arenaShowAll,
    refCollapsed: arenaRefCollapsed,
    offer: state.hs.arenaOffer ?? null,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
    classLadder: state.cloud?.arenaClasses ?? null,
    seasonStart: state.hs.arenaSeason?.startTs ?? 0,
  });
  if (fp === lastArenaFp) return;
  lastArenaFp = fp;
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const contentScroll = ui.$('#content').scrollTop;
  const list = ui.$('#arena-list');
  const empty = ui.$('#arena-empty');
  const legend = ui.$('#arena-legend');
  list.innerHTML = '';
  // 竞技场列表可达数千行卡牌：tile 背景懒加载（P2-15c）
  arenaTiles.reset();
  ui.setActiveTileLoader(arenaTiles);
  empty.style.display = arenaCache.length ? 'none' : '';
  legend.classList.toggle('hidden', !arenaCache.length);

  const season =
    arenaSeasonFromRuns(arenaCache, liveState()!.hs.arenaSeason?.startTs) ??
    liveState()!.hs.arenaSeason;
  const oldSeason = list.querySelector('.arena-season');
  if (oldSeason) oldSeason.remove();
  if (season && season.games > 0) {
    const bar = document.createElement('div');
    bar.className = 'arena-season';
    bar.textContent = [
      fmt('arena.seasonGames', { n: season.games }),
      fmt('arena.record', { w: season.wins, l: season.losses }),
      season.avgWins != null ? fmt('arena.seasonAvgWins', { n: season.avgWins }) : '',
      season.avgScore != null ? fmt('arena.seasonAvgScore', { n: season.avgScore }) : '',
      season.highWins ? fmt('arena.seasonHighWins', { n: season.highWins }) : '',
    ]
      .filter(Boolean)
      .join(' · ');
    list.append(bar);
  }

  const ladders = liveState()!.cloud?.arenaClasses;
  if (ladders && (ladders.underground?.length || ladders.normal?.length)) {
    const mkLadder = (
      titleKey: string,
      rows: { playerClass: string; games: number; wins: number; wr: number }[] | undefined,
    ) => {
      if (!rows?.length) return;
      const box = document.createElement('div');
      box.className = 'arena-class-ladder';
      const h = document.createElement('h3');
      h.textContent = `${t('arena.classLadder')} · ${t(titleKey)}`;
      box.append(h);
      for (const row of rows.slice(0, 12)) {
        const line = document.createElement('div');
        line.className = 'row';
        const klass = tEnum('class', row.playerClass.toUpperCase());
        line.textContent = fmt('arena.classLadderLine', {
          klass,
          wr: row.wr.toFixed(1),
          n: row.games,
        });
        box.append(line);
      }
      list.append(box);
    };
    mkLadder('arena.classLadderUg', ladders.underground);
    mkLadder('arena.classLadderNormal', ladders.normal);
  }

  const high = arenaCache
    .filter((r) => r.wins >= 10)
    .sort((a, b) => b.wins - a.wins || (b.score ?? 0) - (a.score ?? 0));
  if (high.length) {
    const wrap = document.createElement('div');
    wrap.className = 'arena-high-wins';
    const hi = document.createElement('div');
    hi.className = 'arena-season';
    hi.textContent = fmt('arena.highWinList', { n: high.length });
    wrap.append(hi);
    for (const run of high) {
      const row = document.createElement('button');
      row.type = 'button';
      row.className = 'arena-high-win-row';
      row.textContent = [
        fmtTime(run.startTs),
        run.heroName || run.heroCardId || t('arena.hero'),
        fmt('arena.record', { w: run.wins, l: run.losses }),
        run.score != null ? fmt('arena.runScore', { n: run.score.toFixed(1) }) : '',
      ]
        .filter(Boolean)
        .join(' · ');
      row.addEventListener('click', () => {
        arenaShowAll = true;
        const target = list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`);
        if (target) {
          target.scrollIntoView({ block: 'nearest' });
          return;
        }
        lastArenaFp = '';
        renderArena();
        list.querySelector(`[data-run-id="${CSS.escape(run.id)}"]`)?.scrollIntoView({
          block: 'nearest',
        });
      });
      wrap.append(row);
    }
    list.append(wrap);
  }

  // 列表很长时默认只渲染前 N 条，减轻 DOM 压力
  const runs =
    arenaShowAll || arenaCache.length <= ARENA_LIST_LIMIT
      ? arenaCache
      : arenaCache.slice(0, ARENA_LIST_LIMIT);

  for (const run of runs) {
    const card = document.createElement('div');
    card.className = 'card arena-run' + (run.done ? '' : ' in-progress');
    card.dataset.runId = run.id;

    const head = document.createElement('div');
    head.className = 'arena-run-head';
    const time = document.createElement('div');
    time.className = 'arena-run-time';
    time.textContent = fmtTime(run.startTs);
    const hero = document.createElement('div');
    hero.className = 'arena-run-hero';
    hero.textContent = run.heroName || run.heroCardId || t('arena.hero'); // arenaHeroLabel
    hero.title = hero.textContent;
    const rec = document.createElement('div');
    rec.className = 'arena-run-record';
    rec.textContent = fmt('arena.record', { w: run.wins, l: run.losses });
    if (run.score != null) {
      rec.textContent += ` · ${fmt('arena.runScore', { n: run.score.toFixed(1) })}`;
    }
    if (!run.done) {
      const badge = document.createElement('span');
      badge.className = 'arena-run-badge';
      badge.textContent = t('arena.inProgress');
      head.append(time, hero, rec, badge);
    } else {
      head.append(time, hero, rec);
    }
    // 地下竞技场重抽进行中：追加醒目徽章（复用 arena-run-badge 底样式）
    if (run.redrafting) {
      const redraft = document.createElement('span');
      redraft.className = 'arena-run-badge redraft';
      redraft.textContent = tOr('arena.redrafting', 'Redrafting');
      head.append(redraft);
    }
    card.append(head);

    if (!run.done) {
      card.append(mkArenaDraftMeta(run), mkArenaOfferPanel(run), mkArenaRefPanel(run));
    }

    const picksTitle = document.createElement('div');
    picksTitle.className = 'arena-picks-title';
    picksTitle.textContent = fmt('arena.picks', { n: arenaRunDisplayCount(run) });
    card.append(picksTitle);

    if (!run.picks.length) {
      const none = document.createElement('p');
      none.className = 'empty-state empty-state-inline';
      none.textContent = t('arena.noPicks');
      card.append(none);
      list.append(card);
      continue;
    }

    const picks = document.createElement('div');
    picks.className = 'deck-list arena-picks';
    for (const p of run.picks) {
      let pctClass = '';
      let pct = '';
      if (p.wr != null && Number.isFinite(p.wr)) {
        pct = fmt('cloud.wr', { n: Math.round(p.wr) });
        pctClass = wrTone(p.wr);
      }
      const row = ui.mkDeckRow({
        cost: p.cost,
        name: p.name || p.cardId,
        right: p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
        pct,
        pctClass,
        cardId: p.cardId,
      });
      const pctEl = row.querySelector('.pct') as HTMLElement | null;
      if (pctEl && p.wr != null) {
        const source = p.wrKind === 'deck' ? t('arena.refDeckWr') : t('arena.refDrawnWr');
        const bits = [
          p.wrN
            ? fmtOr('arena.wrSample', '{source} · sample {n}', {
                source,
                n: Math.round(p.wrN),
              })
            : source,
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
        ].filter(Boolean);
        pctEl.title = bits.join(' · ');
      }
      picks.append(row);
    }
    card.append(picks);
    list.append(card);
  }

  if (!arenaShowAll && arenaCache.length > ARENA_LIST_LIMIT) {
    const more = document.createElement('button');
    more.type = 'button';
    more.className = 'btn arena-show-more';
    more.textContent = t('arena.showMore');
    more.addEventListener('click', () => {
      arenaShowAll = true;
      renderArena();
    });
    list.append(more);
  }
  ui.setActiveTileLoader(null);
  restoreScrollTop(ui.$('#content'), contentScroll);
  ui.reconcileMainCardPop();
}

export async function maybeRefetchArena(force = false): Promise<void> {
  const state = liveState();
  if (!state) return;
  const key = `${state.game.inGame}|${state.game.result ?? ''}|${getMatchesCache().length}`;
  if (!force && key === arenaKey && arenaLoaded) return;
  arenaKey = key;
  arenaCache = await ui.api.getArenaRuns();
  arenaRev++;
  arenaLoaded = true;
  renderArena();
}

export function scheduleArenaRefetch(): void {
  if (arenaRefetchTimer != null) window.clearTimeout(arenaRefetchTimer);
  arenaRefetchTimer = window.setTimeout(() => {
    arenaRefetchTimer = null;
    if (document.querySelector('#tab-arena.active')) void maybeRefetchArena(true);
    else arenaLoaded = false;
  }, 150);
}

/* ---------- 设置页 ---------- */
