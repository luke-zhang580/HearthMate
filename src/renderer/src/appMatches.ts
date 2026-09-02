/**
 * 主窗战绩页：筛选、图表、明细、回放、分页拉取。
 */
import { currentState } from './shared/context.js';
import { t, fmt, tOr, displayDeckName } from './shared/i18n.js';
import { contentFp as contentFpWith } from './shared/schedule.js';
import { preserveScrollTop, fillSelect } from './shared/dom.js';
import { tEnum, fmtTime, fmtDuration, wrTone } from './shared/format.js';

export interface AppMatchesHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  syncActionButtons(): void;
  reconcileMainCardPop(): void;
  renderDeckLibIfLoaded(): void;
}

let host: AppMatchesHost;
let lastMatchesFp = '';
/** 上次整表重建时的非回放基线指纹：回放局部更新只允许在基线未变时回写 lastMatchesFp */
let lastMatchesBaseFp = '';

export function initAppMatches(h: AppMatchesHost): void {
  host = h;
}

function liveState(): AppState | null {
  return currentState();
}

function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}

export function getMatchesRev(): number {
  return matchesRev;
}

export function getMatchesCache(): MatchRecord[] {
  return matchesCache;
}

export function getMatchesSummary(): MatchSummary | null {
  return matchesSummary;
}

export function onStreamerMatchesOptimistic(): void {
  matchesFetchSeq++;
  matchesKey = '';
  matchesCache = [];
  matchesCacheStreamerMode = true;
  matchesRev++;
  renderMatches();
}

export function onStreamerMatchesRollback(): void {
  matchesCacheStreamerMode = null;
  matchesKey = '';
}

let matchesCache: MatchRecord[] = [];
let matchesTotal = 0;
let matchesDisplayLimit = 200;
let matchesSummary: MatchSummary | null = null;
let matchesSummaryKey = '';
let matchesSummarySeq = 0;
let matchesSummaryRetryTimer: number | null = null;
let matchesSummaryRetryDelayMs = 1000;
let matchesKey = '';
let matchesLoaded = false;
let matchesLastResult = '';
let matchesLastRequestedStreamerMode: boolean | null = null;
let matchesCacheStreamerMode: boolean | null = null;
/** 战绩请求序号：主播模式切换或状态突发时丢弃乱序旧响应。 */
let matchesFetchSeq = 0;
let matchesRetryTimer: number | null = null;
let matchesRetryDelayMs = 1000;
/** 战绩表展开中的稳定记录键（sourceKey；旧记录回退 ts）。 */
const expandedMatchKeys = new Set<string>();

/** 战绩缓存拉取版本号：整表 JSON 不进指纹，重新拉取处自增 */
let matchesRev = 0;

/** 焦点是否在战绩笔记 textarea 内（编辑中跳过整表重建） */
function matchNoteEditing(): boolean {
  const ae = document.activeElement;
  return ae instanceof HTMLTextAreaElement && ae.classList.contains('match-note');
}

/** 焦点是否在卡组库编辑表单的输入框内（按钮除外：保存/收起后需要重建） */

/** 与 matchRecord.matchWlOf 同口径 */
export function wlOf(recs: MatchRecord[]): {
  w: number;
  l: number;
  tied: number;
  decided: number;
  total: number;
  rate: number;
} {
  const w = recs.filter((m) => m.result === 'WON').length;
  const l = recs.filter((m) => m.result === 'LOST').length;
  const tied = recs.filter((m) => m.result === 'TIED').length;
  const total = recs.length;
  const decided = w + l;
  return { w, l, tied, decided, total, rate: decided ? Math.round((w / decided) * 100) : 0 };
}

/** 与 matchRecord.matchUiRecordKey 同口径（不是 stats.matchRecordKey） */
function matchRecordKey(record: MatchRecord): string {
  return record.recordKey ?? (record.sourceKey ? `source:${record.sourceKey}` : `ts:${record.ts}`);
}

function matchOppNameQuery(): string {
  return (host.$('#match-filter-opp') as HTMLInputElement | null)?.value.trim() ?? '';
}

function matchOppNameHits(oppName: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (!oppName) return false;
  const full = oppName.toLowerCase();
  if (full.includes(q)) return true;
  const nick = full.split('#')[0] ?? '';
  return nick.includes(q);
}

export function filteredMatches(): MatchRecord[] {
  const mode = (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const klass = (host.$('#match-filter-class') as HTMLSelectElement | null)?.value ?? '';
  const result = (host.$('#match-filter-result') as HTMLSelectElement | null)?.value ?? '';
  const format = (host.$('#match-filter-format') as HTMLSelectElement | null)?.value ?? '';
  const month = (host.$('#match-filter-month') as HTMLSelectElement | null)?.value ?? '';
  const oppClass = (host.$('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '';
  const noteQ = (host.$('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '';
  const coinPlay = (host.$('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '';
  const duration = (host.$('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '';
  const oppQ = matchOppNameQuery();
  const streamer = !!liveState()?.settings.streamerMode;
  return matchesCache.filter((m) => {
    if (mode && m.gameType !== mode) return false;
    if (klass && m.myClass !== klass) return false;
    if (result && m.result !== result) return false;
    if (format && m.formatType !== format) return false;
    if (month && monthKey(m.ts) !== month) return false;
    if (oppClass && m.oppClass !== oppClass) return false;
    if (noteQ && !(m.note ?? '').toLowerCase().includes(noteQ.toLowerCase())) return false;
    if (coinPlay && m.coinPlay !== coinPlay) return false;
    if (duration) {
      const sec = m.durationSec ?? 0;
      const bucket = sec < 300 ? 'short' : sec <= 900 ? 'mid' : 'long';
      if (bucket !== duration) return false;
    }
    // 主播模式缓存已脱敏，对手名筛只信服务端 get-match-page
    if (!streamer && oppQ && !matchOppNameHits(m.oppName, oppQ)) return false;
    return true;
  });
}

function matchFilterQuery(): {
  gameType: string;
  myClass: string;
  result: string;
  oppName: string;
  formatType: string;
  month: string;
  oppClass: string;
  note: string;
  coinPlay: string;
  duration: string;
} {
  return {
    gameType: (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '',
    myClass: (host.$('#match-filter-class') as HTMLSelectElement | null)?.value ?? '',
    result: (host.$('#match-filter-result') as HTMLSelectElement | null)?.value ?? '',
    oppName: matchOppNameQuery(),
    formatType: (host.$('#match-filter-format') as HTMLSelectElement | null)?.value ?? '',
    month: (host.$('#match-filter-month') as HTMLSelectElement | null)?.value ?? '',
    oppClass: (host.$('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '',
    note: (host.$('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '',
    coinPlay: (host.$('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '',
    duration: (host.$('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '',
  };
}

/** 与 matchRecord.matchFilterKeyOf 同口径 */
function matchFilterKey(): string {
  const query = matchFilterQuery();
  return `${query.gameType}\0${query.myClass}\0${query.result}\0${query.oppName}\0${query.formatType}\0${query.month}\0${query.oppClass}\0${query.note}\0${query.coinPlay}\0${query.duration}`;
}

function cancelMatchSummaryRetry(): void {
  if (matchesSummaryRetryTimer != null) {
    window.clearTimeout(matchesSummaryRetryTimer);
    matchesSummaryRetryTimer = null;
  }
}

function scheduleMatchSummaryRetry(key: string): void {
  if (matchesSummaryRetryTimer != null) return;
  const delay = matchesSummaryRetryDelayMs;
  matchesSummaryRetryTimer = window.setTimeout(() => {
    matchesSummaryRetryTimer = null;
    if (key === matchFilterKey()) void refreshMatchSummary();
  }, delay);
  matchesSummaryRetryDelayMs = Math.min(30_000, delay * 2);
}

async function refreshMatchSummary(): Promise<void> {
  const key = matchFilterKey();
  const seq = ++matchesSummarySeq;
  try {
    const summary = await host.api.getMatchSummary(matchFilterQuery());
    if (seq !== matchesSummarySeq || key !== matchFilterKey()) return;
    matchesSummary = summary;
    matchesSummaryKey = key;
    cancelMatchSummaryRetry();
    matchesSummaryRetryDelayMs = 1000;
    matchesRev++;
    renderMatches();
    host.renderDeckLibIfLoaded();
  } catch {
    if (seq === matchesSummarySeq && key === matchFilterKey()) {
      // 保留上一份同键有效摘要，瞬时 IPC 失败按筛选键退避重试。
      scheduleMatchSummaryRetry(key);
    }
  }
}

function refreshMatchFilters(): void {
  const modeSel = host.$('#match-filter-mode') as HTMLSelectElement;
  const classSel = host.$('#match-filter-class') as HTMLSelectElement;
  const modes =
    matchesSummary?.facets.gameTypes ??
    [...new Set(matchesCache.map((m) => m.gameType).filter(Boolean) as string[])].sort();
  const classes =
    matchesSummary?.facets.myClasses ??
    [...new Set(matchesCache.map((m) => m.myClass).filter(Boolean) as string[])].sort();
  fillSelect(
    modeSel,
    [
      { value: '', label: t('matches.filter.all') },
      ...modes.map((v) => ({ value: v, label: tEnum('gt', v) })),
    ],
    modeSel.value,
  );
  fillSelect(
    classSel,
    [
      { value: '', label: t('matches.filter.all') },
      ...classes.map((v) => ({ value: v, label: tEnum('class', v) })),
    ],
    classSel.value,
  );
  // 结果下拉的「全部/胜/负」文案随语言刷新
  const resultSel = host.$('#match-filter-result') as HTMLSelectElement;
  const cur = resultSel.value;
  resultSel.innerHTML = '';
  for (const [value, key] of [
    ['', 'matches.filter.all'],
    ['WON', 'matches.filter.won'],
    ['LOST', 'matches.filter.lost'],
    ['TIED', 'matches.filter.tied'],
  ] as const) {
    const opt = document.createElement('option');
    opt.value = value;
    opt.textContent = t(key);
    resultSel.append(opt);
  }
  resultSel.value = cur;

  const formatSel = host.$('#match-filter-format') as HTMLSelectElement | null;
  if (formatSel) {
    const formats =
      matchesSummary?.facets.formatTypes ??
      [
        ...new Set(
          matchesCache
            .map((m) => m.formatType)
            .filter((v): v is string => !!v && v !== 'FT_UNKNOWN'),
        ),
      ].sort();
    fillSelect(
      formatSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...formats.map((v) => ({ value: v, label: tEnum('ft', v) })),
      ],
      formatSel.value,
    );
  }
  const monthSel = host.$('#match-filter-month') as HTMLSelectElement | null;
  if (monthSel) {
    const months =
      matchesSummary?.facets.months ?? [...new Set(matchesCache.map((m) => monthKey(m.ts)))].sort();
    fillSelect(
      monthSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...months.map((v) => ({ value: v, label: v })),
      ],
      monthSel.value,
    );
  }
  const oppClassSel = host.$('#match-filter-oppclass') as HTMLSelectElement | null;
  if (oppClassSel) {
    const oppClasses =
      matchesSummary?.facets.oppClasses ??
      [...new Set(matchesCache.map((m) => m.oppClass).filter((v): v is string => !!v))].sort();
    fillSelect(
      oppClassSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...oppClasses.map((v) => ({ value: v, label: tEnum('class', v) })),
      ],
      oppClassSel.value,
    );
  }
  const coinSel = host.$('#match-filter-coinplay') as HTMLSelectElement | null;
  if (coinSel) {
    const keep = coinSel.value;
    fillSelect(
      coinSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'play', label: t('matches.filter.play') },
        { value: 'coin', label: t('matches.filter.coin') },
      ],
      keep,
    );
  }
  const durSel = host.$('#match-filter-duration') as HTMLSelectElement | null;
  if (durSel) {
    const keepDur = durSel.value;
    fillSelect(
      durSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'short', label: t('matches.filter.durShort') },
        { value: 'mid', label: t('matches.filter.durMid') },
        { value: 'long', label: t('matches.filter.durLong') },
      ],
      keepDur,
    );
  }
}

export function renderBarStats(
  container: HTMLElement,
  groups: Map<string, MatchRecord[]>,
  labelOf: (k: string) => string,
): void {
  container.innerHTML = '';
  const entries = [...groups.entries()].sort((a, b) => b[1].length - a[1].length);
  if (!entries.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    container.append(hint);
    return;
  }
  for (const [key, recs] of entries) {
    const { w, l, rate } = wlOf(recs);
    const row = document.createElement('div');
    row.className = 'bar-row';
    const lab = document.createElement('div');
    lab.className = 'bar-label';
    lab.textContent = labelOf(key);
    const track = document.createElement('div');
    track.className = 'bar-track';
    const fill = document.createElement('div');
    fill.className = 'bar-fill ' + wrTone(rate);
    fill.style.width = `${rate}%`;
    track.append(fill);
    const text = document.createElement('div');
    text.className = 'bar-text';
    text.textContent = fmt('matches.barLine', { w, l, rate });
    row.append(lab, track, text);
    container.append(row);
  }
}

function renderBarSummary(
  container: HTMLElement,
  groups: Record<string, MatchSummaryBucket>,
  labelOf: (key: string) => string,
): void {
  container.innerHTML = '';
  const entries = Object.entries(groups).sort((a, b) => b[1].total - a[1].total);
  if (!entries.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    container.append(hint);
    return;
  }
  for (const [key, bucket] of entries) {
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    const row = document.createElement('div');
    row.className = 'bar-row';
    const lab = document.createElement('div');
    lab.className = 'bar-label';
    lab.textContent = labelOf(key);
    const track = document.createElement('div');
    track.className = 'bar-track';
    const fill = document.createElement('div');
    fill.className = `bar-fill ${wrTone(rate)}`;
    fill.style.width = `${rate}%`;
    track.append(fill);
    const text = document.createElement('div');
    text.className = 'bar-text';
    text.textContent = fmt('matches.barLine', { w: bucket.w, l: bucket.l, rate });
    row.append(lab, track, text);
    container.append(row);
  }
}

function renderMatchCharts(recs: MatchRecord[], summary?: MatchSummary): void {
  // 0 记录：整体隐藏趋势/职业图表空壳，避免只剩标题框
  const trendCard = document.querySelector('.matches-trend') as HTMLElement | null;
  const statsGrid = document.querySelector('.stats-grid') as HTMLElement | null;
  if (!(summary?.total ?? recs.length)) {
    if (trendCard) trendCard.style.display = 'none';
    if (statsGrid) statsGrid.style.display = 'none';
    renderBgStats(recs, summary);
    return;
  }
  if (trendCard) trendCard.style.display = '';
  if (statsGrid) statsGrid.style.display = '';

  const byClass = new Map<string, MatchRecord[]>();
  const vsClass = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const mine = m.myClass || '_';
    const opp = m.oppClass || '_';
    if (!byClass.has(mine)) byClass.set(mine, []);
    byClass.get(mine)!.push(m);
    if (!vsClass.has(opp)) vsClass.set(opp, []);
    vsClass.get(opp)!.push(m);
  }
  const labelClass = (key: string) => (key === '_' ? t('misc.unknown') : tEnum('class', key));
  const labelCoin = (key: string) =>
    key === 'play' ? t('matches.filter.play') : key === 'coin' ? t('matches.filter.coin') : key;
  const labelDuration = (key: string) =>
    key === 'short'
      ? t('matches.filter.durShort')
      : key === 'mid'
        ? t('matches.filter.durMid')
        : key === 'long'
          ? t('matches.filter.durLong')
          : key;
  if (summary) {
    renderBarSummary(host.$('#stats-by-class'), summary.byClass, labelClass);
    renderBarSummary(host.$('#stats-vs-class'), summary.vsClass, labelClass);
    renderBarSummary(host.$('#stats-by-coin'), summary.byCoin ?? {}, labelCoin);
    renderBarSummary(host.$('#stats-by-duration'), summary.byDuration ?? {}, labelDuration);
  } else {
    renderBarStats(host.$('#stats-by-class'), byClass, labelClass);
    renderBarStats(host.$('#stats-vs-class'), vsClass, labelClass);
    const byCoin = new Map<string, MatchRecord[]>();
    const byDuration = new Map<string, MatchRecord[]>();
    for (const m of recs) {
      if (m.coinPlay === 'coin' || m.coinPlay === 'play') {
        if (!byCoin.has(m.coinPlay)) byCoin.set(m.coinPlay, []);
        byCoin.get(m.coinPlay)!.push(m);
      }
      // 与 matchRecord.matchDurationBucket 同口径：0 秒进 short，不丢
      if (typeof m.durationSec === 'number' && Number.isFinite(m.durationSec)) {
        const bucket = m.durationSec < 300 ? 'short' : m.durationSec <= 900 ? 'mid' : 'long';
        if (!byDuration.has(bucket)) byDuration.set(bucket, []);
        byDuration.get(bucket)!.push(m);
      }
    }
    renderBarStats(host.$('#stats-by-coin'), byCoin, labelCoin);
    renderBarStats(host.$('#stats-by-duration'), byDuration, labelDuration);
  }
  renderMatchTrend(recs, summary);
  renderBgStats(recs, summary);
}

function bgPlacesFromRecords(recs: readonly MatchRecord[]): number[] {
  const wall = [0, 0, 0, 0, 0, 0, 0, 0];
  for (const m of recs) {
    if (m.bgPlace == null || m.bgPlace < 1) continue;
    wall[Math.min(8, Math.floor(m.bgPlace)) - 1]++;
  }
  return wall;
}

function isBattlegroundsMatch(m: MatchRecord): boolean {
  // 前缀判定覆盖 Duo 等全部战棋变体，与 tracker.isBattlegroundsType 同口径
  return !!m.gameType && m.gameType.startsWith('GT_BATTLEGROUNDS');
}

/** 战棋总览 + 按英雄表现；无战棋局或筛到非战棋模式时隐藏 */
function renderBgStats(filtered: MatchRecord[], summary?: MatchSummary): void {
  const wrap = host.$('#matches-bg-stats') as HTMLElement | null;
  if (!wrap) return;
  const mode = (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const bgRecs = filtered.filter(isBattlegroundsMatch);
  const bgSummary = summary?.bg;
  const bgGames = bgSummary?.games ?? bgRecs.length;
  const modeIsNonBg = !!mode && !mode.startsWith('GT_BATTLEGROUNDS'); // bgStatsShouldShow
  if (!bgGames || modeIsNonBg) {
    wrap.style.display = 'none';
    return;
  }
  wrap.style.display = '';

  const withPlace = bgRecs.filter((m) => m.bgPlace != null);
  const n = bgSummary?.placeN ?? withPlace.length;
  const placeSum = bgSummary?.placeSum ?? withPlace.reduce((s, m) => s + (m.bgPlace ?? 0), 0);
  const avgPlace = n ? placeSum / n : 0;
  const top4 = bgSummary?.top4 ?? (n ? withPlace.filter((m) => (m.bgPlace ?? 99) <= 4).length : 0);
  const top1 = bgSummary?.top1 ?? (n ? withPlace.filter((m) => m.bgPlace === 1).length : 0);
  const pct = (a: number, b: number) => (b ? Math.round((a / b) * 100) : 0); // pctOf

  const overview = host.$('#matches-bg-overview');
  overview.innerHTML = '';
  const stats: [string, string][] = [
    [t('matches.bgGames'), String(bgGames)],
    [t('matches.bgAvgPlace'), n ? avgPlace.toFixed(1) : '—'],
    [t('matches.bgTop4'), n ? `${pct(top4, n)}%` : '—'],
    [t('matches.bgTop1'), n ? `${pct(top1, n)}%` : '—'],
  ];
  for (const [label, value] of stats) {
    const cell = document.createElement('div');
    cell.className = 'bg-stat';
    const lab = document.createElement('div');
    lab.className = 'bg-stat-label';
    lab.textContent = label;
    const val = document.createElement('div');
    val.className = 'bg-stat-value';
    val.textContent = value;
    cell.append(lab, val);
    overview.append(cell);
  }

  const wallCounts = bgPlacesFromRecords(bgRecs);
  if (wallCounts.some((n) => n > 0)) {
    const wall = document.createElement('div');
    wall.className = 'bg-place-wall';
    wall.title = t('matches.bgPlaceWall');
    const max = Math.max(1, ...wallCounts);
    wallCounts.forEach((count, i) => {
      const col = document.createElement('span');
      col.className = 'col';
      const bar = document.createElement('i');
      bar.style.height = `${Math.round((count / max) * 100)}%`;
      const lab = document.createElement('span');
      lab.textContent = String(i + 1);
      col.append(bar, lab);
      wall.append(col);
    });
    overview.append(wall);
  }

  // 按英雄聚合
  const byHero = new Map<string, { name: string; recs: MatchRecord[] }>();
  for (const m of bgRecs) {
    const id = m.bgHeroCardId;
    if (!id) continue;
    if (!byHero.has(id)) byHero.set(id, { name: m.bgHeroName || id, recs: [] });
    byHero.get(id)!.recs.push(m);
  }
  const heroBody = host.$('#matches-bg-heroes-body');
  heroBody.innerHTML = '';
  const rows = bgSummary
    ? Object.entries(bgSummary.heroes)
        .map(([cardId, hero]) => ({
          cardId,
          name: hero.name,
          games: hero.games,
          placeN: hero.placeN,
          placeSum: hero.placeSum,
          top4: hero.top4,
          top1: hero.top1,
        }))
        .sort((a, b) => b.games - a.games)
    : [...byHero.entries()]
        .map(([cardId, hero]) => {
          const places = hero.recs.filter((m) => m.bgPlace != null);
          return {
            cardId,
            name: hero.name,
            games: hero.recs.length,
            placeN: places.length,
            placeSum: places.reduce((sum, match) => sum + (match.bgPlace ?? 0), 0),
            top4: places.filter((match) => (match.bgPlace ?? 99) <= 4).length,
            top1: places.filter((match) => match.bgPlace === 1).length,
          };
        })
        .sort((a, b) => b.games - a.games);
  if (!rows.length) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 5;
    td.className = 'empty-state empty-state-inline';
    td.textContent = t('matches.noStats');
    tr.append(td);
    heroBody.append(tr);
    return;
  }
  for (const {
    cardId,
    name,
    games,
    placeN: pn,
    placeSum: heroPlaceSum,
    top4: t4,
    top1: t1,
  } of rows) {
    const avg = pn ? heroPlaceSum / pn : 0;
    const tr = document.createElement('tr');
    tr.dataset.cardId = cardId;
    const mk = (text: string, num = false) => {
      const td = document.createElement('td');
      td.textContent = text;
      td.title = text;
      if (num) td.className = 'num';
      return td;
    };
    tr.append(
      mk(name),
      mk(String(games), true),
      mk(pn ? avg.toFixed(1) : '—', true),
      mk(pn ? `${pct(t4, pn)}%` : '—', true),
      mk(pn ? `${pct(t1, pn)}%` : '—', true),
    );
    heroBody.append(tr);
  }
}

/** ts → YYYY-MM（本地时区；与 matchRecord.matchMonthKey 同口径） */
function monthKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

/** 从最新记录往回数同结果（WON/LOST）次数（与 matchRecord.matchStreakFrom 同口径） */
function computeStreak(recs: MatchRecord[]): { kind: 'WON' | 'LOST'; n: number } | null {
  const sorted = [...recs].sort((a, b) => b.ts - a.ts);
  if (!sorted.length) return null;
  const first = sorted[0]!.result;
  if (first !== 'WON' && first !== 'LOST') return null;
  let n = 0;
  for (const m of sorted) {
    if (m.result !== first) break;
    n++;
  }
  return n > 0 ? { kind: first, n } : null;
}

/** 按月柱状趋势：柱高=场次，柱内绿/红比例=胜率 */
function renderMatchTrend(recs: MatchRecord[], summary?: MatchSummary): void {
  const chart = host.$('#matches-trend-chart');
  const streakEl = host.$('#matches-streak');
  if (!chart || !streakEl) return;
  chart.innerHTML = '';

  const streak = summary?.streak
    ? { kind: summary.streak.result, n: summary.streak.count }
    : computeStreak(recs);
  if (streak) {
    streakEl.textContent = fmt(streak.kind === 'WON' ? 'matches.streakWin' : 'matches.streakLoss', {
      n: streak.n,
    });
    streakEl.className = 'streak-badge ' + (streak.kind === 'WON' ? 'win' : 'loss');
    streakEl.style.display = '';
  } else {
    streakEl.textContent = '';
    streakEl.className = 'streak-badge';
    streakEl.style.display = 'none';
  }

  const byMonth = new Map<string, MatchRecord[]>();
  for (const m of recs) {
    const k = monthKey(m.ts);
    if (!byMonth.has(k)) byMonth.set(k, []);
    byMonth.get(k)!.push(m);
  }
  const months = summary ? Object.keys(summary.months).sort() : [...byMonth.keys()].sort();
  if (!months.length) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = t('matches.noStats');
    chart.append(hint);
    return;
  }

  const maxN = Math.max(
    ...months.map((key) => summary?.months[key]?.total ?? byMonth.get(key)?.length ?? 0),
    1,
  );
  for (const ym of months) {
    const list = byMonth.get(ym) ?? [];
    const bucket = summary?.months[ym];
    const w = bucket?.w ?? wlOf(list).w;
    const l = bucket?.l ?? wlOf(list).l;
    const tied = bucket?.tied ?? wlOf(list).tied;
    const total = bucket?.total ?? list.length;
    const decided = w + l;
    const rate = decided ? Math.round((w / decided) * 100) : 0;
    const col = document.createElement('div');
    col.className = 'trend-col';
    col.title = fmt('matches.monthBar', { ym, n: total, rate });

    const bar = document.createElement('div');
    bar.className = 'trend-bar';
    bar.style.height = `${Math.max(6, Math.round((total / maxN) * 100))}%`;

    const lossFill = document.createElement('div');
    lossFill.className = 'trend-fill loss';
    lossFill.style.flex = String(l);
    const tieFill = document.createElement('div');
    tieFill.className = 'trend-fill tie';
    tieFill.style.flex = String(tied);
    const winFill = document.createElement('div');
    winFill.className = 'trend-fill win';
    winFill.style.flex = String(w);
    bar.append(lossFill, tieFill, winFill);

    const lab = document.createElement('div');
    lab.className = 'trend-label';
    lab.textContent = ym.slice(5); // MM

    col.append(bar, lab);
    chart.append(col);
  }
  renderRankSparkline(recs);
}

/** 与 matchRecord.matchRankScore 同口径 */
function matchRankScore(rank: MatchRecord['rank']): number | undefined {
  if (!rank) return undefined;
  if (rank.legend != null && rank.legend > 0) return 10_000 - rank.legend;
  if (rank.league == null || !Number.isFinite(rank.league)) return undefined;
  return rank.league * 10 - (rank.stars ?? 0);
}

function renderRankSparkline(recs: MatchRecord[]): void {
  const chartEl = host.$('#matches-rank-chart');
  if (!chartEl) return;
  chartEl.innerHTML = '';
  const points = recs
    .filter((m) => m.rank)
    .sort((a, b) => a.ts - b.ts)
    .map((m) => ({ ts: m.ts, score: matchRankScore(m.rank) }))
    .filter((p): p is { ts: number; score: number } => p.score != null);
  if (points.length < 2) {
    chartEl.style.display = 'none';
    return;
  }
  chartEl.style.display = '';
  const title = document.createElement('div');
  title.className = 'hint';
  title.textContent = t('matches.rankTrend');
  const min = Math.min(...points.map((p) => p.score));
  const max = Math.max(...points.map((p) => p.score));
  const span = Math.max(1, max - min);
  const w = 320;
  const h = 48;
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  svg.setAttribute('class', 'rank-spark');
  const coords = points.map((p, i) => {
    const x = (i / (points.length - 1)) * (w - 4) + 2;
    const y = h - 4 - ((p.score - min) / span) * (h - 8);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const poly = document.createElementNS('http://www.w3.org/2000/svg', 'polyline');
  poly.setAttribute('fill', 'none');
  poly.setAttribute('stroke', 'currentColor');
  poly.setAttribute('stroke-width', '1.5');
  poly.setAttribute('points', coords.join(' '));
  svg.append(poly);
  chartEl.append(title, svg);
}

/** 离屏 canvas 绘制 900×500 战绩分享图（深色底 + 系统蓝描边） */
function buildShareImageDataUrl(recs: MatchRecord[], summary?: MatchSummary): string {
  const W = 900;
  const H = 500;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d')!;
  const gold = '#0a84ff';
  const goldDim = '#409cff';
  const bg = '#1c1c1e';
  const panel = '#2c2c2e';
  const text = '#f5f5f7';
  const muted = 'rgba(255, 255, 255, 0.6)';

  // 背景
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, W, H);
  // 金色描边
  ctx.strokeStyle = gold;
  ctx.lineWidth = 3;
  ctx.strokeRect(12, 12, W - 24, H - 24);
  ctx.strokeStyle = goldDim;
  ctx.lineWidth = 1;
  ctx.strokeRect(20, 20, W - 40, H - 40);

  // 标题
  ctx.fillStyle = gold;
  ctx.font =
    'bold 36px -apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText('HearthMate', 48, 68);

  const local = wlOf(recs);
  const w = summary?.w ?? local.w;
  const l = summary?.l ?? local.l;
  const tied = summary?.tied ?? local.tied;
  const total = summary?.total ?? local.total;
  const rate = w + l ? Math.round((w / (w + l)) * 100) : 0;
  let rangeText = t('share.noData');
  const firstTs = summary?.firstTs;
  const lastTs = summary?.lastTs;
  if ((firstTs != null && lastTs != null) || recs.length) {
    const times =
      firstTs != null && lastTs != null
        ? [firstTs, lastTs]
        : recs.map((m) => m.ts).sort((a, b) => a - b);
    const fmtD = (ts: number) =>
      new Date(ts).toLocaleDateString(liveState()?.lang ?? 'zh-CN', {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      });
    rangeText = fmt('share.range', { from: fmtD(times[0]!), to: fmtD(times[times.length - 1]!) });
  }
  ctx.fillStyle = muted;
  ctx.font =
    '16px -apple-system, "SF Pro Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.fillText(rangeText, 48, 98);

  // 大数字：场次 / 胜率
  ctx.fillStyle = panel;
  roundRect(ctx, 48, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.games'), 68, 148);
  ctx.fillStyle = text;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(String(total), 68, 204);

  ctx.fillStyle = panel;
  roundRect(ctx, 308, 120, 240, 110, 10);
  ctx.fill();
  ctx.strokeStyle = goldDim;
  ctx.stroke();
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.winrate'), 328, 148);
  ctx.fillStyle = gold;
  ctx.font = 'bold 48px "Segoe UI", "Microsoft YaHei", sans-serif';
  const rateText = `${rate}%`;
  const rateWidth = ctx.measureText(rateText).width;
  ctx.fillText(rateText, 328, 204);
  ctx.fillStyle = muted;
  ctx.font = '14px "Segoe UI", "Microsoft YaHei", sans-serif';
  const record = tied ? `${w}-${l}-${tied}T` : `${w}-${l}`;
  ctx.fillText(record, 328 + rateWidth + 16, 204);

  // 分职业胜率前 5
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.byClass'), 48, 270);

  const localByClass: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = m.myClass || '_';
    const bucket = (localByClass[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const topClasses = Object.entries(summary?.byClass ?? localByClass)
    .sort((a, b) => b[1].total - a[1].total)
    .slice(0, 5);
  let y = 292;
  for (const [klass, bucket] of topClasses) {
    const decided = bucket.w + bucket.l;
    const st = {
      w: bucket.w,
      l: bucket.l,
      rate: decided ? Math.round((bucket.w / decided) * 100) : 0,
    };
    const label = klass === '_' ? t('misc.unknown') : tEnum('class', klass);
    ctx.fillStyle = text;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(label, 48, y + 12);
    // 条背景
    ctx.fillStyle = '#3a3a3c';
    roundRect(ctx, 160, y, 280, 14, 4);
    ctx.fill();
    // 胜率填充
    if (st.rate > 0) {
      ctx.fillStyle = st.rate >= 56 ? '#30d158' : st.rate < 45 ? '#ff453a' : '#0a84ff';
      roundRect(ctx, 160, y, Math.max(4, (280 * st.rate) / 100), 14, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.fillText(fmt('matches.barLine', { w: st.w, l: st.l, rate: st.rate }), 450, y + 12);
    y += 28;
  }
  if (!topClasses.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 48, y + 12);
  }

  // 月度趋势迷你条
  ctx.fillStyle = gold;
  ctx.font = 'bold 16px "Segoe UI", "Microsoft YaHei", sans-serif';
  ctx.fillText(t('share.trend'), 580, 270);

  const localByMonth: Record<string, MatchSummaryBucket> = Object.create(null) as Record<
    string,
    MatchSummaryBucket
  >;
  for (const m of recs) {
    const k = monthKey(m.ts);
    const bucket = (localByMonth[k] ??= { w: 0, l: 0, tied: 0, total: 0 });
    bucket.total++;
    if (m.result === 'WON') bucket.w++;
    else if (m.result === 'LOST') bucket.l++;
    else if (m.result === 'TIED') bucket.tied++;
  }
  const monthStats = summary?.months ?? localByMonth;
  const months = Object.keys(monthStats).sort().slice(-8);
  const maxN = Math.max(...months.map((k) => monthStats[k]!.total), 1);
  const barW = 28;
  const gap = 10;
  const baseX = 580;
  const baseY = 430;
  const maxH = 120;
  months.forEach((ym, i) => {
    const bucket = monthStats[ym]!;
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    const h = Math.max(6, Math.round((bucket.total / maxN) * maxH));
    const x = baseX + i * (barW + gap);
    const barY = baseY - h;
    // 负部分（红）在下、胜部分（金）在上 —— 简化为整柱金色按胜率混合
    ctx.fillStyle = '#3a3a3c';
    roundRect(ctx, x, barY, barW, h, 4);
    ctx.fill();
    const winH = Math.round((h * rate) / 100);
    if (winH > 0) {
      ctx.fillStyle = '#30d158';
      roundRect(ctx, x, baseY - winH, barW, winH, 4);
      ctx.fill();
    }
    ctx.fillStyle = muted;
    ctx.font = '11px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(ym.slice(5), x + 4, baseY + 16);
  });
  if (!months.length) {
    ctx.fillStyle = muted;
    ctx.font = '13px "Segoe UI", "Microsoft YaHei", sans-serif';
    ctx.fillText(t('share.noData'), 580, 300);
  }

  return canvas.toDataURL('image/png');
}

function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

/* ---------- 战绩页 ---------- */
const MATCH_COL_COUNT = 7; // 与 matchRecord.MATCH_COL_COUNT 同口径

/** 出牌列表；旧记录无数据时显示占位 */
function renderPlayedList(
  cards: { cardId: string; name: string; count: number }[] | undefined,
): HTMLElement {
  if (!cards || cards.length === 0) {
    const p = document.createElement('p');
    p.className = 'hint';
    p.textContent = t('matches.noDetail');
    return p;
  }
  const ul = document.createElement('ul');
  ul.className = 'match-played-list';
  for (const c of cards) {
    const li = document.createElement('li');
    li.textContent = `${c.name} ×${c.count}`; // playedCardLine
    li.title = c.name;
    ul.append(li);
  }
  return ul;
}

/** 展开行的逐步回放游标；缺省 = 显示全部 */
const matchReplayStep = new Map<string, number>();
let matchReplayPlayTimer: number | null = null;
let matchReplayPlayKey = '';
let matchReplayFocus = '';

function stopMatchReplayPlay(): void {
  if (matchReplayPlayTimer != null) {
    window.clearInterval(matchReplayPlayTimer);
    matchReplayPlayTimer = null;
  }
  matchReplayPlayKey = '';
}

function isMatchesTabActive(): boolean {
  return !!document.querySelector('#tab-matches.active');
}

/** 非回放的基线指纹输入：lang / rev / 筛选 / 展开集。回放游标单独拼接 */
function matchesBaseFpInput(): unknown {
  return {
    lang: liveState()!.lang,
    rev: matchesRev,
    filters: [
      (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-class') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-result') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-format') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-month') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '',
      matchOppNameQuery(),
      (host.$('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '',
      (host.$('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '',
    ],
    expanded: [...expandedMatchKeys],
  };
}

/** 与 renderMatches 指纹同口径；局部位移后必须回写 lastMatchesFp，避免步进被当成整表 dirty */
function matchesContentFp(): string {
  return contentFp({
    base: matchesBaseFpInput(),
    replay: [...matchReplayStep.entries()],
  });
}

/**
 * 回放局部更新后回写指纹。只有基线（非回放部分）与上次整表重建一致时才回写：
 * 若基线已变（例如笔记编辑中 renderMatches 故意提前返回、指纹未落盘的待渲染变更），
 * 回写会把这笔变更一并吸收、导致 blur 兜底重建被跳过 → 保持 lastMatchesFp 陈旧，
 * 让下一次 renderMatches 正常走整表重建。
 */
function syncMatchesReplayFp(): void {
  if (!liveState()) return;
  if (contentFp(matchesBaseFpInput()) !== lastMatchesBaseFp) return;
  lastMatchesFp = matchesContentFp();
}

function findMatchByKey(recordKey: string): MatchRecord | undefined {
  return matchesCache.find((m) => matchRecordKey(m) === recordKey);
}

function findMatchDetailRow(recordKey: string): HTMLTableRowElement | null {
  return (
    [...document.querySelectorAll<HTMLTableRowElement>('tr.match-detail-row')].find(
      (row) => row.dataset.matchKey === recordKey,
    ) ?? null
  );
}

function findMatchTimeline(recordKey: string): HTMLElement | null {
  return findMatchDetailRow(recordKey)?.querySelector('.match-timeline') ?? null;
}

/** 与 matchRecord.playsThroughStep 同口径 */
function playsThroughStep<T extends { side: string }>(
  events: readonly T[],
  step: number,
  side: string,
): T[] {
  const slice = step < 0 ? events : events.slice(0, Math.max(0, step + 1));
  return slice.filter((ev) => ev.side === side);
}

/** 与 matchRecord.countPlaysByCard 同口径 */
function countPlaysByCard(
  plays: readonly { cardId: string; name: string }[],
): { cardId: string; name: string; count: number }[] {
  const map = new Map<string, { cardId: string; name: string; count: number }>();
  for (const p of plays) {
    const cur = map.get(p.cardId);
    if (cur) cur.count++;
    else map.set(p.cardId, { cardId: p.cardId, name: p.name, count: 1 });
  }
  return [...map.values()];
}

function fillReplayThrough(
  through: HTMLElement,
  events: readonly MatchTimelinePlay[],
  step: number,
): void {
  through.replaceChildren();
  const head = document.createElement('div');
  head.className = 'hint';
  head.textContent = t('matches.replayThrough');
  through.append(head);
  for (const side of ['me', 'opp'] as const) {
    const cards = countPlaysByCard(playsThroughStep(events, step, side));
    if (!cards.length) continue;
    const label = document.createElement('div');
    label.className = 'hint';
    label.textContent = side === 'me' ? t('matches.replayMine') : t('matches.replayOpp');
    through.append(label, renderPlayedList(cards));
  }
}

/** 只滚时间轴列表，不带动 #content */
function scrollReplayCurrentIntoView(wrap: HTMLElement, playEl: HTMLElement | undefined): void {
  const list = wrap.querySelector<HTMLElement>('.match-timeline-list');
  if (!list || !playEl) return;
  const listRect = list.getBoundingClientRect();
  const playRect = playEl.getBoundingClientRect();
  const relTop = playRect.top - listRect.top + list.scrollTop;
  const relBottom = relTop + playEl.offsetHeight;
  if (relTop < list.scrollTop) list.scrollTop = relTop;
  else if (relBottom > list.scrollTop + list.clientHeight) {
    list.scrollTop = relBottom - list.clientHeight;
  }
}

function replayBarEl<T extends HTMLElement>(wrap: HTMLElement, role: string): T | null {
  return wrap.querySelector<T>(`[data-replay="${role}"]`);
}

/** 步进态：只改该展开行时间轴高亮 / 控件 / 累计出牌，不碰列表与图表 */
function applyMatchReplayDom(recordKey: string): boolean {
  const wrap = findMatchTimeline(recordKey);
  const events = findMatchByKey(recordKey)?.timeline;
  if (!wrap || !events?.length || !matchReplayStep.has(recordKey)) return false;
  const step = Math.max(0, Math.min(events.length - 1, matchReplayStep.get(recordKey)!));
  const plays = [...wrap.querySelectorAll<HTMLElement>('.match-timeline-play')];
  if (plays.length !== events.length) return false;
  const prev = replayBarEl<HTMLButtonElement>(wrap, 'prev');
  const next = replayBarEl<HTMLButtonElement>(wrap, 'next');
  const pos = replayBarEl<HTMLElement>(wrap, 'pos');
  const play = replayBarEl<HTMLButtonElement>(wrap, 'play');
  if (!prev || !next || !pos || !play) return false;
  plays.forEach((row, i) => {
    row.classList.toggle('dim', i > step);
    row.classList.toggle('current', i === step);
  });
  prev.disabled = step <= 0;
  next.disabled = step >= events.length - 1;
  pos.textContent = fmt('matches.replayStep', { n: step + 1, total: events.length });
  const playing = matchReplayPlayKey === recordKey && matchReplayPlayTimer != null;
  play.textContent = playing ? t('matches.replayPause') : t('matches.replayPlay');
  const jump = replayBarEl<HTMLSelectElement>(wrap, 'jump');
  const currentTurn = events[step]?.turn;
  if (jump && currentTurn != null) jump.value = String(currentTurn);
  let through = wrap.querySelector<HTMLElement>('.match-replay-through');
  if (!through) {
    through = document.createElement('div');
    through.className = 'match-replay-through';
    wrap.append(through);
  }
  fillReplayThrough(through, events, step);
  scrollReplayCurrentIntoView(wrap, plays[step]);
  syncMatchesReplayFp();
  return true;
}

/** 进入/退出逐步回放：只替换该行 .match-timeline */
function replaceMatchTimeline(recordKey: string): boolean {
  const rec = findMatchByKey(recordKey);
  const detail = findMatchDetailRow(recordKey);
  if (!detail || !rec) {
    syncMatchesReplayFp();
    return false;
  }
  const next = renderMatchTimeline(rec.timeline, recordKey);
  const old = detail.querySelector('.match-timeline');
  if (old && next) old.replaceWith(next);
  else if (old && !next) old.remove();
  else if (!old && next) {
    const actions = detail.querySelector('.btn-row');
    const td = detail.querySelector('td.match-detail');
    if (actions) actions.before(next);
    else td?.prepend(next);
  }
  syncMatchesReplayFp();
  return true;
}

function refreshMatchReplayRow(recordKey: string, structural: boolean): void {
  const ok = structural ? replaceMatchTimeline(recordKey) : applyMatchReplayDom(recordKey);
  if (ok) return;
  if (!structural && replaceMatchTimeline(recordKey)) return;
  syncMatchesReplayFp();
}

function setMatchReplayStep(recordKey: string, rawStep: number): void {
  const events = findMatchByKey(recordKey)?.timeline;
  if (!events?.length) return;
  const wasStepping = matchReplayStep.has(recordKey);
  matchReplayStep.set(recordKey, Math.max(0, Math.min(events.length - 1, rawStep)));
  matchReplayFocus = recordKey;
  refreshMatchReplayRow(recordKey, !wasStepping);
}

function tickMatchReplayPlay(recordKey: string): void {
  if (!isMatchesTabActive()) {
    stopMatchReplayPlay();
    applyMatchReplayDom(recordKey);
    return;
  }
  if (!expandedMatchKeys.has(recordKey)) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
    return;
  }
  const events = findMatchByKey(recordKey)?.timeline;
  if (!events?.length) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
    return;
  }
  const cur = matchReplayStep.get(recordKey) ?? 0;
  if (cur >= events.length - 1) {
    stopMatchReplayPlay();
    if (!applyMatchReplayDom(recordKey)) replaceMatchTimeline(recordKey);
    return;
  }
  matchReplayStep.set(recordKey, cur + 1);
  if (!applyMatchReplayDom(recordKey)) {
    stopMatchReplayPlay();
    syncMatchesReplayFp();
  }
}

function startMatchReplayPlay(recordKey: string): void {
  const prevKey = matchReplayPlayKey;
  stopMatchReplayPlay();
  if (prevKey && prevKey !== recordKey) applyMatchReplayDom(prevKey);
  matchReplayPlayKey = recordKey;
  matchReplayPlayTimer = window.setInterval(() => {
    tickMatchReplayPlay(recordKey);
  }, 900);
  applyMatchReplayDom(recordKey);
}

function toggleMatchReplay(recordKey: string): void {
  if (matchReplayStep.has(recordKey)) {
    stopMatchReplayPlay();
    matchReplayStep.delete(recordKey);
    if (matchReplayFocus === recordKey) matchReplayFocus = '';
  } else {
    matchReplayStep.set(recordKey, 0);
    matchReplayFocus = recordKey;
  }
  refreshMatchReplayRow(recordKey, true);
}

function renderMatchTimeline(
  events: MatchTimelinePlay[] | undefined,
  recordKey?: string,
): HTMLElement | null {
  if (!events) return null;
  const wrap = document.createElement('div');
  wrap.className = 'match-timeline';
  const title = document.createElement('h3');
  title.textContent = t('matches.timeline');
  wrap.append(title);
  if (events.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'hint';
    empty.textContent = t('matches.timelineEmpty');
    wrap.append(empty);
    return wrap;
  }
  const stepping = recordKey != null && matchReplayStep.has(recordKey);
  const step = stepping
    ? Math.max(0, Math.min(events.length - 1, matchReplayStep.get(recordKey)!))
    : -1;
  if (recordKey) {
    const bar = document.createElement('div');
    bar.className = 'match-replay-bar';
    const toggle = document.createElement('button');
    toggle.type = 'button';
    toggle.className = 'btn';
    toggle.textContent = stepping ? t('matches.replayAll') : t('matches.replay');
    toggle.addEventListener('click', () => {
      toggleMatchReplay(recordKey);
    });
    bar.append(toggle);
    if (stepping) {
      const prev = document.createElement('button');
      prev.type = 'button';
      prev.className = 'btn';
      prev.dataset.replay = 'prev';
      prev.textContent = t('matches.replayPrev');
      prev.disabled = step <= 0;
      prev.addEventListener('click', () => {
        setMatchReplayStep(recordKey, (matchReplayStep.get(recordKey) ?? 0) - 1);
      });
      const next = document.createElement('button');
      next.type = 'button';
      next.className = 'btn';
      next.dataset.replay = 'next';
      next.textContent = t('matches.replayNext');
      next.disabled = step >= events.length - 1;
      next.addEventListener('click', () => {
        setMatchReplayStep(recordKey, (matchReplayStep.get(recordKey) ?? 0) + 1);
      });
      const pos = document.createElement('span');
      pos.className = 'hint';
      pos.dataset.replay = 'pos';
      pos.textContent = fmt('matches.replayStep', { n: step + 1, total: events.length });
      bar.append(prev, next, pos);
      const turns = [...new Set(events.map((ev) => ev.turn))];
      if (turns.length > 1) {
        const jump = document.createElement('select');
        jump.dataset.replay = 'jump';
        jump.setAttribute('aria-label', t('matches.replayTurn'));
        for (const turn of turns) {
          const opt = document.createElement('option');
          opt.value = String(turn);
          opt.textContent = fmt('matches.timelineTurn', { n: turn });
          jump.append(opt);
        }
        const currentTurn = events[step]?.turn;
        if (currentTurn != null) jump.value = String(currentTurn);
        jump.addEventListener('change', () => {
          const want = Number(jump.value);
          const idx = (findMatchByKey(recordKey)?.timeline ?? events).findIndex(
            (ev) => ev.turn === want,
          );
          if (idx >= 0) setMatchReplayStep(recordKey, idx);
        });
        bar.append(jump);
      }
      const playing = matchReplayPlayKey === recordKey && matchReplayPlayTimer != null;
      const play = document.createElement('button');
      play.type = 'button';
      play.className = 'btn';
      play.dataset.replay = 'play';
      play.textContent = playing ? t('matches.replayPause') : t('matches.replayPlay');
      play.addEventListener('click', () => {
        const nowPlaying = matchReplayPlayKey === recordKey && matchReplayPlayTimer != null;
        if (nowPlaying) {
          stopMatchReplayPlay();
          applyMatchReplayDom(recordKey);
          return;
        }
        startMatchReplayPlay(recordKey);
      });
      bar.append(play);
    }
    wrap.append(bar);
  }
  const list = document.createElement('div');
  list.className = 'match-timeline-list';
  let lastTurn = Number.NaN;
  events.forEach((ev, i) => {
    if (ev.turn !== lastTurn) {
      lastTurn = ev.turn;
      const turn = document.createElement('div');
      turn.className = 'match-timeline-turn';
      turn.textContent = fmt('matches.timelineTurn', { n: ev.turn });
      if (recordKey) {
        turn.tabIndex = 0;
        const jumpTurn = () => setMatchReplayStep(recordKey, i);
        turn.addEventListener('click', jumpTurn);
        turn.addEventListener('keydown', (e) => {
          if (e.key !== 'Enter' && e.key !== ' ') return;
          e.preventDefault();
          jumpTurn();
        });
      }
      list.append(turn);
    }
    const row = document.createElement('div');
    row.className = 'match-timeline-play ' + (ev.side === 'me' ? 'me' : 'opp');
    if (stepping && i > step) row.classList.add('dim');
    if (stepping && i === step) row.classList.add('current');
    row.dataset.cardId = ev.cardId;
    const side = document.createElement('span');
    side.className = 'side';
    side.textContent = ev.side === 'me' ? t('matches.timelineMe') : t('matches.timelineOpp');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = ev.name;
    row.append(side, name);
    list.append(row);
  });
  wrap.append(list);
  if (stepping) {
    const through = document.createElement('div');
    through.className = 'match-replay-through';
    fillReplayThrough(through, events, step);
    wrap.append(through);
  }
  return wrap;
}

function renderMatchDetailRow(m: MatchRecord): HTMLTableRowElement {
  const tr = document.createElement('tr');
  tr.className = 'match-detail-row';
  const recordKey = matchRecordKey(m);
  tr.dataset.matchKey = recordKey;
  const td = document.createElement('td');
  td.colSpan = MATCH_COL_COUNT;
  td.className = 'match-detail';

  // 卡组名（竞技场空名 → 模式名）；无名字且非竞技场则不占行
  const deckLabel = displayDeckName(m.deckName, m.gameType);
  if (deckLabel) {
    const deckLine = document.createElement('div');
    deckLine.className = 'match-deck-name';
    deckLine.textContent = deckLabel;
    td.append(deckLine);
  }

  // 格式（标准/狂野/经典/扭曲）；旧记录缺 formatType 或未知格式时不占行
  if (m.formatType && m.formatType !== 'FT_UNKNOWN') {
    // matchFormatKnown
    const ftLine = document.createElement('div');
    ftLine.className = 'match-format-line';
    ftLine.textContent = `${tOr('matches.format', 'Format')}：${tEnum('ft', m.formatType)}`;
    td.append(ftLine);
  }
  if (m.coinPlay === 'play' || m.coinPlay === 'coin') {
    const coinLine = document.createElement('div');
    coinLine.className = 'match-format-line';
    coinLine.textContent = `${t('matches.coinPlay')}：${t(
      m.coinPlay === 'play' ? 'matches.filter.play' : 'matches.filter.coin',
    )}`;
    td.append(coinLine);
  }

  const timeline = renderMatchTimeline(m.timeline, recordKey);
  if (timeline) td.append(timeline);

  const actions = document.createElement('div');
  actions.className = 'btn-row';
  if (m.oppPlayed?.length) {
    const importOpp = document.createElement('button');
    importOpp.type = 'button';
    importOpp.className = 'btn';
    importOpp.textContent = t('matches.importOppDeck');
    importOpp.addEventListener('click', () => {
      const key = matchRecordKey(m);
      void host.api.importOppFromMatch(key).then((res) => {
        importOpp.textContent = res.ok ? t('matches.importOppOk') : t('matches.importOppFail');
      });
    });
    actions.append(importOpp);
  }
  const exportReplay = document.createElement('button');
  exportReplay.type = 'button';
  exportReplay.className = 'btn';
  exportReplay.textContent = t('matches.exportReplay');
  exportReplay.addEventListener('click', () => {
    void host.api.exportMatchReplay(matchRecordKey(m));
  });
  actions.append(exportReplay);
  if (m.bgLastCombat && (m.bgLastCombat.mine.length || m.bgLastCombat.opp.length)) {
    const copyBoard = document.createElement('button');
    copyBoard.type = 'button';
    copyBoard.className = 'btn';
    copyBoard.textContent = t('matches.copyBoard');
    copyBoard.addEventListener('click', () => {
      const json = JSON.stringify({ v: 1, ...m.bgLastCombat });
      void navigator.clipboard.writeText(json).then(
        () => {
          copyBoard.textContent = t('matches.copyBoardOk');
        },
        () => {
          copyBoard.textContent = t('matches.copyBoardFail');
        },
      );
    });
    actions.append(copyBoard);
  }
  td.append(actions);

  const grid = document.createElement('div');
  grid.className = 'match-detail-grid';

  const myCol = document.createElement('div');
  const myTitle = document.createElement('h3');
  myTitle.textContent = t('matches.myPlayed');
  myCol.append(myTitle, renderPlayedList(m.myPlayed));

  const oppCol = document.createElement('div');
  const oppTitle = document.createElement('h3');
  oppTitle.textContent = t('matches.oppPlayed');
  oppCol.append(oppTitle, renderPlayedList(m.oppPlayed));

  const noteCol = document.createElement('div');
  noteCol.className = 'match-note-wrap';
  const noteTitle = document.createElement('h3');
  noteTitle.textContent = t('matches.note');
  const ta = document.createElement('textarea');
  ta.className = 'match-note';
  ta.rows = 4;
  ta.placeholder = t('matches.notePlaceholder');
  ta.value = m.note ?? '';
  const hint = document.createElement('span');
  hint.className = 'match-note-hint';
  hint.setAttribute('role', 'status');
  hint.setAttribute('aria-live', 'polite');
  ta.addEventListener('blur', () => {
    const value = ta.value;
    // 乐观更新缓存：保存期间若触发重建，新建的行也能拿到最新草稿而非旧值
    const rec = matchesCache.find((record) => matchRecordKey(record) === recordKey);
    const prevNote = rec?.note;
    if (rec) rec.note = value;
    void (async () => {
      try {
        const ok = await host.api.setMatchNote(recordKey, value);
        if (!ok) throw new Error('save failed');
      } catch {
        if (rec) rec.note = prevNote;
        hint.setAttribute('role', 'alert');
        hint.textContent = t('matches.noteSaveFailed');
        return;
      }
      hint.setAttribute('role', 'status');
      hint.textContent = t('matches.noteSaved');
      window.setTimeout(() => {
        if (hint.textContent === t('matches.noteSaved')) hint.textContent = '';
      }, 1600);
      // 同步摘要行的笔记标记
      const summary = [...document.querySelectorAll<HTMLTableRowElement>('tr.match-row')].find(
        (row) => row.dataset.matchKey === recordKey,
      );
      const mark = summary?.querySelector('.match-note-mark');
      const has = !!value.trim();
      summary?.classList.toggle('has-note', has);
      if (mark) (mark as HTMLElement).style.display = has ? '' : 'none';
      // 编辑期间被跳过的重建在此兜底补上（fp 未变则直接跳过，不打断保存提示）
      renderMatches();
    })();
  });
  // 明细内点击不触发行折叠
  td.addEventListener('click', (e) => e.stopPropagation());
  noteCol.append(noteTitle, ta, hint);

  grid.append(myCol, oppCol, noteCol);
  td.append(grid);
  tr.append(td);
  return tr;
}

export function renderMatches(): void {
  if (!liveState()) return;
  // 指纹含 replay 游标：整表重建（筛选/展开/rev）按当前步进画时间轴。
  // 回放 tick / 单步走 applyMatchReplayDom 并 syncMatchesReplayFp，避免步进把整表标 dirty。
  const fp = matchesContentFp();
  if (fp === lastMatchesFp) return;
  // 笔记编辑中：跳过整表重建，保住焦点/光标与未保存草稿；fp 不落盘，blur 保存后兜底补渲染
  if (matchNoteEditing()) return;
  lastMatchesFp = fp;
  lastMatchesBaseFp = contentFp(matchesBaseFpInput());
  // 重建会瞬时清空整表使 #content 滚动位置钳到 0：重建前后保持（P2-15a）
  preserveScrollTop(host.$('#content'), renderMatchesContent);
  host.reconcileMainCardPop();
}

function renderMatchesContent(): void {
  if (!liveState()) return;
  refreshMatchFilters();
  const body = host.$('#matches-body');
  body.innerHTML = '';
  const empty = host.$('#matches-empty');
  const wr = host.$('#winrate');
  const table = host.$('#matches-table');
  const clickHint = host.$('#matches-click-hint');
  const cap = host.$('#matches-cap');
  const more = host.$('#btn-matches-more') as HTMLButtonElement;
  const filtered = filteredMatches();
  const recs = [...filtered].reverse();
  const summary = matchesSummaryKey === matchFilterKey() ? matchesSummary : null;
  const hasRows = recs.length > 0;
  empty.style.display = hasRows ? 'none' : '';
  empty.textContent = matchesCache.length ? t('matches.emptyFiltered') : t('matches.empty'); // matchesEmptyKey
  table.style.display = hasRows ? '' : 'none';
  clickHint.style.display = hasRows ? '' : 'none';
  more.classList.toggle(
    'hidden',
    recs.length <= matchesDisplayLimit && matchesCache.length >= matchesTotal, // matchesMoreHidden
  );

  const localWl = wlOf(filtered);
  const w = summary?.w ?? localWl.w;
  const l = summary?.l ?? localWl.l;
  const tied = summary?.tied ?? localWl.tied;
  const total = summary?.total ?? localWl.total;
  const decided = w + l;
  const rate = decided ? Math.round((w / decided) * 100) : 0;
  wr.textContent = total
    ? tied
      ? fmt('matches.winrateWithTies', { rate, won: w, lost: l, tied, decided, total })
      : fmt('matches.winrate', { rate, won: w, total: decided })
    : '';
  renderMatchCharts(filtered, summary ?? undefined);

  const shown = recs.slice(0, matchesDisplayLimit);
  if (recs.length > matchesDisplayLimit || matchesCache.length < matchesTotal) {
    cap.classList.remove('hidden');
    cap.textContent = fmt('matches.showingLatest', {
      n: shown.length,
      total: summary?.total ?? Math.max(recs.length, matchesTotal),
    });
  } else {
    cap.classList.add('hidden');
    cap.textContent = '';
  }

  for (const m of shown) {
    const recordKey = matchRecordKey(m);
    const tr = document.createElement('tr');
    tr.className = 'match-row';
    tr.dataset.matchKey = recordKey;
    tr.tabIndex = 0;
    tr.setAttribute('role', 'button');
    const expanded = expandedMatchKeys.has(recordKey);
    tr.setAttribute('aria-expanded', expanded ? 'true' : 'false');
    const hasNote = !!(m.note && m.note.trim()); // matchRowHasNote
    if (hasNote) tr.classList.add('has-note');
    if (expanded) tr.classList.add('expanded');

    const isBg = isBattlegroundsMatch(m);
    const resultText =
      isBg && m.bgPlace != null
        ? fmt('matches.bgPlace', { n: m.bgPlace })
        : tEnum('result', m.result);
    const resultCls = m.result === 'WON' ? 'win' : m.result === 'LOST' ? 'loss' : '';
    const oppText = isBg
      ? t('matches.bgLobby')
      : `${tEnum('class', m.oppClass)}${m.oppName ? ` (${m.oppName.split('#')[0]})` : ''}`;

    const cells: [string, string?][] = [
      [fmtTime(m.ts)],
      [tEnum('gt', m.gameType)],
      [tEnum('class', m.myClass)],
      [oppText],
      [resultText, resultCls],
      [String(m.turns)],
      [m.durationSec ? fmtDuration(m.durationSec) : '—'],
    ];
    cells.forEach(([text, cls], i) => {
      const td = document.createElement('td');
      if (i === 0) {
        const span = document.createElement('span');
        span.textContent = text;
        td.append(span);
        const mark = document.createElement('span');
        mark.className = 'match-note-mark';
        mark.title = t('matches.hasNote');
        mark.textContent = '✎';
        mark.style.display = hasNote ? '' : 'none';
        td.append(mark);
      } else {
        td.textContent = text;
      }
      if (i === 3) td.title = text;
      if (cls) td.className = cls;
      tr.append(td);
    });

    const toggleExpand = () => {
      if (expandedMatchKeys.has(recordKey)) {
        expandedMatchKeys.delete(recordKey);
        if (matchReplayPlayKey === recordKey) stopMatchReplayPlay();
      } else {
        expandedMatchKeys.add(recordKey);
      }
      renderMatches();
    };
    tr.addEventListener('click', toggleExpand);
    tr.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter' && e.key !== ' ') return;
      const tgt = e.target;
      if (
        tgt instanceof HTMLElement &&
        tgt !== tr &&
        tgt.closest('button, a, input, textarea, select')
      ) {
        return;
      }
      e.preventDefault();
      toggleExpand();
    });
    body.append(tr);

    if (expandedMatchKeys.has(recordKey)) {
      body.append(renderMatchDetailRow(m));
    }
  }
}

function scheduleMatchesRetry(): void {
  if (matchesRetryTimer != null) return;
  const delay = matchesRetryDelayMs;
  matchesRetryTimer = window.setTimeout(() => {
    matchesRetryTimer = null;
    void maybeRefetchMatches(true);
  }, delay);
  matchesRetryDelayMs = Math.min(30_000, delay * 2);
}

export async function maybeRefetchMatches(force = false): Promise<void> {
  const state = liveState();
  if (!state) return;
  const streamerMode = !!state.settings.streamerMode;
  const result = state.game.result ?? '';
  const enteredTerminal = !!result && result !== matchesLastResult;
  matchesLastResult = result;
  const modeChanged = matchesLastRequestedStreamerMode !== streamerMode;
  matchesLastRequestedStreamerMode = streamerMode;
  // 初始一次、主播模式切换一次、每局首次进入终局一次；清场/开局不再重复拉全量历史。
  if (!force && matchesLoaded && !modeChanged && !enteredTerminal) return;
  const reason = force
    ? `force:${state.matchesRevision}`
    : !matchesLoaded
      ? 'initial'
      : modeChanged
        ? 'privacy'
        : `result:${result}`;
  const filterKey = matchFilterKey();
  const key = `${reason}|${streamerMode ? 1 : 0}|${filterKey}`;
  if (key === matchesKey) return;
  matchesKey = key;
  const seq = ++matchesFetchSeq;
  // 隐私边界优先：切入主播模式后，在脱敏 IPC 返回前绝不保留旧的真实 BattleTag DOM/缓存。
  if (streamerMode && matchesCacheStreamerMode !== true) {
    matchesCache = [];
    matchesRev++;
    renderMatches();
  }
  try {
    const page = await host.api.getMatchPage({
      offset: 0,
      limit: 200,
      ...matchFilterQuery(),
    });
    if (
      seq !== matchesFetchSeq ||
      !!liveState()?.settings.streamerMode !== streamerMode ||
      filterKey !== matchFilterKey()
    ) {
      return;
    }
    matchesCache = page.records;
    matchesTotal = page.total || page.records.length;
    matchesDisplayLimit = 200;
    matchesLoaded = true;
    matchesCacheStreamerMode = streamerMode;
    if (matchesRetryTimer != null) {
      window.clearTimeout(matchesRetryTimer);
      matchesRetryTimer = null;
    }
    matchesRetryDelayMs = 1000;
    matchesKey = '';
    matchesRev++;
    renderMatches();
    void refreshMatchSummary();
    host.renderDeckLibIfLoaded();
    host.syncActionButtons();
  } catch {
    if (seq !== matchesFetchSeq) return;
    // 允许后续 state/render 重试；主播模式下继续保持空缓存，绝不回显未脱敏旧值。
    matchesKey = '';
    matchesLoaded = false;
    if (streamerMode) {
      matchesCache = [];
      matchesCacheStreamerMode = true;
      matchesRev++;
      renderMatches();
    }
    scheduleMatchesRetry();
  }
}

/** 战绩页：筛选 / 导出 / 备份 / 分享图 / 加载更早 */
export function bindMatchesEvents(): void {
  const bumpMatchFilters = () => {
    stopMatchReplayPlay();
    cancelMatchSummaryRetry();
    matchesSummaryRetryDelayMs = 1000;
    matchesSummarySeq++;
    matchesFetchSeq++;
    matchesKey = '';
    matchesLoaded = false;
    matchesCache = [];
    matchesTotal = 0;
    matchesSummaryKey = '';
    matchesDisplayLimit = 200;
    renderMatches();
    void maybeRefetchMatches(true);
    void refreshMatchSummary();
    host.syncActionButtons();
  };
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (btn.dataset.tab === 'matches') return;
      const key = matchReplayPlayKey;
      if (!key) return;
      stopMatchReplayPlay();
      applyMatchReplayDom(key);
    });
  });
  for (const id of [
    '#match-filter-mode',
    '#match-filter-class',
    '#match-filter-result',
    '#match-filter-format',
    '#match-filter-month',
    '#match-filter-oppclass',
    '#match-filter-coinplay',
    '#match-filter-duration',
  ]) {
    const el = document.querySelector(id);
    el?.addEventListener('change', bumpMatchFilters);
  }
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    const target = e.target;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement
    ) {
      return;
    }
    const recordKey = matchReplayFocus || [...matchReplayStep.keys()].at(-1);
    if (!recordKey || !matchReplayStep.has(recordKey)) return;
    const cur = matchReplayStep.get(recordKey) ?? 0;
    setMatchReplayStep(recordKey, e.key === 'ArrowLeft' ? cur - 1 : cur + 1);
    e.preventDefault();
  });
  const oppInput = host.$('#match-filter-opp') as HTMLInputElement | null;
  if (oppInput) {
    let timer: number | null = null;
    const fire = () => {
      timer = null;
      bumpMatchFilters();
    };
    oppInput.addEventListener('input', () => {
      if (timer != null) window.clearTimeout(timer);
      timer = window.setTimeout(fire, 280);
    });
    oppInput.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (timer != null) window.clearTimeout(timer);
      fire();
    });
  }
  const noteInput = host.$('#match-filter-note') as HTMLInputElement | null;
  if (noteInput) {
    let timer: number | null = null;
    const fire = () => {
      timer = null;
      bumpMatchFilters();
    };
    noteInput.addEventListener('input', () => {
      if (timer != null) window.clearTimeout(timer);
      timer = window.setTimeout(fire, 280);
    });
    noteInput.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (timer != null) window.clearTimeout(timer);
      fire();
    });
  }

  const setIoMsg = (ok: boolean, text: string) => {
    const msg = host.$('#matches-io-msg');
    msg.textContent = text;
    msg.className = ok ? 'hint ok' : 'hint';
  };

  host.$('#btn-export-csv').addEventListener('click', async () => {
    const btn = host.$('#btn-export-csv') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await host.api.exportMatchesCsv();
      if (res.ok && res.path) setIoMsg(true, fmt('matches.export.ok', { path: res.path }));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.export.cancel' : 'matches.export.err'));
    } catch {
      setIoMsg(false, t('matches.export.err'));
    } finally {
      host.syncActionButtons();
    }
  });

  host.$('#btn-backup').addEventListener('click', async () => {
    const btn = host.$('#btn-backup') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await host.api.backupData();
      if (res.ok && res.copied.length)
        setIoMsg(true, fmt('matches.backup.ok', { files: res.copied.join(', ') }));
      else if (res.ok) setIoMsg(false, t('matches.backup.empty'));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.backup.cancel' : 'matches.backup.err'));
    } catch {
      setIoMsg(false, t('matches.backup.err'));
    } finally {
      host.syncActionButtons();
    }
  });

  host.$('#btn-share-image').addEventListener('click', async () => {
    const btn = host.$('#btn-share-image') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const summary =
        matchesSummaryKey === matchFilterKey() ? (matchesSummary ?? undefined) : undefined;
      const dataURL = buildShareImageDataUrl(filteredMatches(), summary);
      const res = await host.api.saveShareImage(dataURL);
      if (res.ok && res.path) setIoMsg(true, fmt('matches.share.ok', { path: res.path }));
      else if (res.error === 'cancel') setIoMsg(false, t('matches.share.cancel'));
      else setIoMsg(false, t('matches.share.err'));
    } catch {
      setIoMsg(false, t('matches.share.err'));
    } finally {
      host.syncActionButtons();
    }
  });

  host.$('#btn-matches-more').addEventListener('click', async () => {
    const button = host.$('#btn-matches-more') as HTMLButtonElement;
    if (button.disabled) return;
    if (filteredMatches().length > matchesDisplayLimit) {
      matchesDisplayLimit += 200;
      matchesRev++;
      renderMatches();
      return;
    }
    if (matchesCache.length >= matchesTotal) return;
    const streamerMode = !!liveState()?.settings.streamerMode;
    const seq = matchesFetchSeq;
    const filterKey = matchFilterKey();
    button.disabled = true;
    try {
      const page = await host.api.getMatchPage({
        offset: matchesCache.length,
        limit: 200,
        ...matchFilterQuery(),
      });
      if (
        seq !== matchesFetchSeq ||
        !!liveState()?.settings.streamerMode !== streamerMode ||
        filterKey !== matchFilterKey()
      ) {
        return;
      }
      const seen = new Set(matchesCache.map(matchRecordKey));
      const older = page.records.filter((record) => !seen.has(matchRecordKey(record)));
      matchesCache = [...older, ...matchesCache];
      matchesTotal = page.total;
      matchesDisplayLimit += 200;
      matchesRev++;
      renderMatches();
    } finally {
      button.disabled = false;
    }
  });
}
