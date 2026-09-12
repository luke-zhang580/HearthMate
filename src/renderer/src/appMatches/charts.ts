/**
 * 图表：职业/先后手/时长柱状、战棋总览与英雄表、月度趋势与连胜、段位折线。
 */
import { t, fmt } from '../shared/i18n.js';
import { tEnum, wrTone } from '../shared/format.js';
import {
  isBattlegroundsType,
  matchDurationBucket,
  matchRankScore,
} from '../../../shared/matches.js';
import { bgPlaceBarHeightPx } from '../../../shared/overlay.js';
import { host, st } from './state.js';
import { wlOf, monthKey } from './filters.js';

export function renderBarStats(
  container: HTMLElement,
  groups: Map<string, { result: string }[]>,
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

export function renderMatchCharts(recs: MatchRecord[], summary?: MatchSummary): void {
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
      // 分桶单源 src/shared/matches.matchDurationBucket：0 秒进 short，不丢（R-14）
      if (typeof m.durationSec === 'number' && Number.isFinite(m.durationSec)) {
        const bucket = matchDurationBucket(m.durationSec);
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

export function isBattlegroundsMatch(m: MatchRecord): boolean {
  return isBattlegroundsType(m.gameType);
}

/** 战棋总览 + 按英雄表现；无战棋局或筛到非战棋模式时隐藏 */
function renderBgStats(filtered: MatchRecord[], summary?: MatchSummary): void {
  const wrap = host.$('#matches-bg-stats') as HTMLElement | null;
  if (!wrap) return;
  const mode = (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const bgRecs = filtered.filter(isBattlegroundsMatch);
  const bgSummary = summary?.bg;
  const bgGames = bgSummary?.games ?? bgRecs.length;
  const modeIsNonBg = !!mode && !isBattlegroundsType(mode); // bgStatsShouldShow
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

  // 名次墙：摘要带 places 时用服务端全量，否则退回本地已加载记录，并在 title 标明口径（R-18）
  const summaryPlaces = bgSummary?.places;
  const wallFromSummary = Array.isArray(summaryPlaces) && summaryPlaces.length === 8;
  const wallCounts = wallFromSummary
    ? summaryPlaces.map((n) => Math.max(0, n))
    : bgPlacesFromRecords(bgRecs);
  if (wallCounts.some((n) => n > 0)) {
    const wall = document.createElement('div');
    wall.className = 'bg-place-wall';
    wall.title = wallFromSummary
      ? t('matches.bgPlaceWall')
      : `${t('matches.bgPlaceWall')} · ${fmt('matches.showingLatest', { n: bgRecs.length, total: bgGames })}`;
    const max = Math.max(1, ...wallCounts);
    wallCounts.forEach((count, i) => {
      const col = document.createElement('span');
      col.className = 'col';
      const bar = document.createElement('i');
      // 像素高度（单源：shared/overlay.bgPlaceBarHeightPx）；百分比在 auto 高度的父列里失效（P2-27）
      bar.style.height = `${bgPlaceBarHeightPx(count, max)}px`;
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
    td.colSpan = document.querySelectorAll('#matches-bg-heroes thead th').length || 5; // R-25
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
    // 无摘要时同一列表只算一次 wlOf（R-10）
    const local = bucket ? null : wlOf(list);
    const w = bucket?.w ?? local!.w;
    const l = bucket?.l ?? local!.l;
    const tied = bucket?.tied ?? local!.tied;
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
  // 段位折线只有本地已加载记录（无服务端全量）：标明样本范围（R-18）
  title.textContent =
    recs.length < st.matchesTotal
      ? `${t('matches.rankTrend')} · ${fmt('matches.showingLatest', { n: recs.length, total: st.matchesTotal })}`
      : t('matches.rankTrend');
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
