/**
 * 战棋曲线与会话回顾（F1-04，WP-4B）：
 *
 * - 战棋统计卡里的 Duo 汇总（B3-11 已把 Duo 分桶放进 get-match-summary，这里补上展示）与
 *   单人 / Duo 两条 MMR 曲线（本地已加载记录的 `bgRating`，与段位曲线同口径标注样本范围）；
 * - 战绩页的「今日会话回顾」卡：`state.session`（「今日会话」开关打开时才有）的胜负、连胜，
 *   单人 / Duo 各一组的场次 / 场均名次 / 前四（Duo 前二）/ 第一率 / MMR 变化与名次墙。
 *   IR-H2-04：胜负 / 连胜只算非战棋局（宿主同口径）；当天只打了战棋时卡片照样出现，
 *   头部写「今日战棋 n 局，不计胜负」，下面只有战棋两组。
 *
 * 各宿主节点缺失时一律跳过（独立面板窗 / 旧 HTML，铁律 5）。
 */
import type { SessionRecapVM } from '../../../shared/contract/index.js';
import {
  bgRatingSeries,
  ratingSeriesStats,
  signedDelta,
  type RatingPoint,
} from '../../../shared/matchInsights.js';
import { bgPlaceBarHeightPx } from '../../../shared/overlay.js';
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtPlural } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { setTip } from '../ui/tip.js';
import { buildSparkline } from './sparkline.js';
import { st } from './state.js';
import { q } from './ui.js';

type BgBucket = MatchSummary['bg'];

function pctText(num: number | undefined, den: number): string {
  return den > 0 && num != null ? `${Math.round((num / den) * 100)}%` : '—';
}

/** `.metric.mini` 小格（与战棋总览同一结构，§5.5） */
function appendMiniMetrics(host: HTMLElement, cells: readonly [string, string][]): void {
  for (const [label, value] of cells) {
    const cell = document.createElement('div');
    cell.className = 'metric mini';
    const lab = document.createElement('div');
    lab.className = 'label';
    lab.textContent = label;
    const val = document.createElement('div');
    val.className = value === '—' ? 'value empty' : 'value';
    val.textContent = value;
    cell.append(lab, val);
    host.append(cell);
  }
}

/**
 * 名次墙：`counts[i]` = 第 i+1 名的局数；`winCut` 之后的名次柱标 `.bottom`（单人 4、Duo 2）。
 * 柱高按像素算（shared/overlay.bgPlaceBarHeightPx，P2-27）。
 * 「今日会话」与「战棋统计」两处共用这一份（IR2-E-17：统计卡原先内联再写一遍、从不挂 `.bottom`，
 * 同一页上会话墙第 5–8 名是红柱、统计墙同一张图全绿）。
 */
export function buildPlaceWall(counts: readonly number[], winCut: number): HTMLElement {
  const wall = document.createElement('div');
  wall.className = 'bg-place-wall';
  setTip(wall, t('matches.bgPlaceWall'));
  const max = Math.max(1, ...counts);
  counts.forEach((count, i) => {
    const col = document.createElement('span');
    col.className = i + 1 > winCut ? 'col bottom' : 'col';
    const bar = document.createElement('i');
    bar.style.height = `${bgPlaceBarHeightPx(count, max)}px`;
    const lab = document.createElement('span');
    lab.textContent = String(i + 1);
    col.append(bar, lab);
    wall.append(col);
  });
  return wall;
}

/** Duo 英雄表：英雄 / 场次 / 场均 / 前二率 / 第一率（IR-B-06；前二来自桶里英雄的 top2） */
function renderDuoHeroes(duo: BgBucket): void {
  const body = q('#matches-bg-duo-heroes-body');
  if (!body) return;
  body.replaceChildren();
  const rows = Object.values(duo.heroes).sort((a, b) => b.games - a.games);
  for (const h of rows) {
    const tr = document.createElement('tr');
    const cell = (value: string, num = false): HTMLTableCellElement => {
      const td = document.createElement('td');
      td.textContent = value;
      setTip(td, value);
      if (num) td.className = 'num';
      return td;
    };
    tr.append(
      cell(h.name),
      cell(String(h.games), true),
      cell(h.placeN ? (h.placeSum / h.placeN).toFixed(1) : '—', true),
      cell(pctText(h.top2, h.placeN), true),
      cell(pctText(h.top1, h.placeN), true),
    );
    body.append(tr);
  }
}

/**
 * 战棋统计卡里的 Duo 汇总：4 队、名次 1–4、以前二为胜（B3-11）；没有 Duo 局时隐藏。
 * `duo` 是摘要的 `bgDuo`，摘要未到时由调用方按本地记录算（shared/matchInsights.bgBucketFromRecords）。
 */
export function renderBgDuoOverview(duo: BgBucket | undefined): void {
  const block = q('#matches-bg-duo');
  const host = q('#matches-bg-duo-overview');
  if (!block || !host) return;
  host.replaceChildren();
  if (!duo || !duo.games) {
    block.classList.add('hidden');
    q('#matches-bg-duo-heroes-body')?.replaceChildren();
    return;
  }
  block.classList.remove('hidden');
  const n = duo.placeN;
  appendMiniMetrics(host, [
    [t('matches.bgGames'), String(duo.games)],
    [t('matches.bgAvgPlace'), n ? (duo.placeSum / n).toFixed(1) : '—'],
    [t('matches.bgTop2'), pctText(duo.top2, n)],
    [t('matches.bgTop1'), pctText(duo.top1, n)],
  ]);
  const places = duo.places;
  if (places && places.length === 4 && places.some((x) => x > 0)) {
    host.append(buildPlaceWall(places, 2));
  }
  renderDuoHeroes(duo);
}

/** 一条 MMR 曲线；点数不足两个时隐藏并返回 false */
function drawRatingCurve(
  el: HTMLElement | null,
  label: string,
  points: readonly RatingPoint[],
  partial: boolean,
): boolean {
  if (!el) return false;
  el.replaceChildren();
  const stats = ratingSeriesStats(points);
  if (!stats || points.length < 2) {
    el.classList.add('hidden');
    return false;
  }
  el.classList.remove('hidden');
  const title = document.createElement('div');
  title.className = 'hint';
  const line = fmt('matches.bgRatingLine', {
    label,
    last: stats.last,
    delta: signedDelta(stats.delta),
  });
  // 与段位曲线同口径（R-18）：只有本地已加载记录，缓存没装下全量时标明样本范围
  title.textContent = partial
    ? `${line} · ${fmtPlural('matches.showingLatest', st.matchesTotal, { n: st.matchesCache.length, total: st.matchesTotal })}`
    : line;
  el.append(
    title,
    buildSparkline(
      points.map((p) => p.rating),
      fmtPlural('matches.bgRatingAria', points.length, { label, last: stats.last }),
      String(stats.last),
    ),
  );
  return true;
}

/** 单人 / Duo 两条 MMR 曲线（分数是两套，不画在一条线上，B3-11） */
export function renderBgRatingCurves(recs: readonly MatchRecord[]): void {
  const block = q('#matches-bg-rating');
  if (!block) return;
  const { solo, duo } = bgRatingSeries(recs);
  const partial = st.matchesCache.length < st.matchesTotal;
  const a = drawRatingCurve(q('#matches-bg-rating-solo'), t('matches.bgRatingSolo'), solo, partial);
  const b = drawRatingCurve(q('#matches-bg-rating-duo'), t('matches.bgRatingDuo'), duo, partial);
  block.classList.toggle('hidden', !a && !b);
}

/** 会话回顾里的一组（单人 / Duo） */
function sessionBucket(
  label: string,
  cells: readonly [string, string][],
  places: readonly number[] | undefined,
  winCut: number,
): HTMLElement {
  const box = document.createElement('div');
  box.className = 'session-bucket';
  const head = document.createElement('h3');
  head.textContent = label;
  const row = document.createElement('div');
  row.className = 'bg-overview metric-row';
  appendMiniMetrics(row, cells);
  if (places && places.some((x) => x > 0)) row.append(buildPlaceWall(places, winCut));
  box.append(head, row);
  return box;
}

function sessionRecordText(s: SessionRecapVM): string {
  const record =
    s.tied > 0
      ? fmtPlural('matches.recordWithTies', s.tied, { w: s.wins, l: s.losses })
      : `${s.wins}-${s.losses}`;
  if (!s.streak) return record;
  const streak = fmt(s.streak.result === 'WON' ? 'matches.streakWin' : 'matches.streakLoss', {
    n: s.streak.count,
  });
  return `${record} · ${streak}`;
}

/**
 * 「今日会话回顾」卡。按自己的内容指纹更新（会话随落库变，不进战绩表指纹）；
 * 指纹记在卡节点上，整页重建 / 测试换 DOM 时新节点照常画。
 */
export function renderSessionReview(): void {
  const card = q('#matches-session');
  const body = q('#matches-session-body');
  if (!card || !body) return;
  const state = liveState();
  const s = state?.settings.showSession ? (state.session ?? null) : null;
  const total = s ? s.wins + s.losses + s.tied : 0;
  // IR-H2-04：wins / losses / tied 只算非战棋；只打了战棋的一天也要出卡（战棋两组）
  const bgToday = s ? (s.bgGames ?? 0) + (s.bgDuoGames ?? 0) : 0;
  const fp = contentFp({ lang: state?.lang ?? '', s: total || bgToday ? s : null });
  if (card.dataset.fp === fp) return;
  card.dataset.fp = fp;
  const recordEl = q('#matches-session-record');
  body.replaceChildren();
  if (!s || (!total && !bgToday)) {
    card.classList.add('hidden');
    if (recordEl) recordEl.textContent = '';
    return;
  }
  card.classList.remove('hidden');
  if (recordEl) {
    recordEl.textContent = total ? sessionRecordText(s) : fmtPlural('session.bgOnlyToday', bgToday);
  }
  if (s.bgGames > 0) {
    body.append(
      sessionBucket(
        t('matches.session.solo'),
        [
          [t('matches.bgGames'), String(s.bgGames)],
          [t('matches.bgAvgPlace'), s.bgAvgPlace != null ? s.bgAvgPlace.toFixed(1) : '—'],
          [t('matches.bgTop4'), pctText(s.bgTop4, s.bgGames)],
          [t('matches.bgTop1'), pctText(s.bgTop1, s.bgGames)],
          [t('matches.session.ratingDelta'), signedDelta(s.bgRatingDelta)],
        ],
        s.bgPlaces,
        4,
      ),
    );
  }
  const duoGames = s.bgDuoGames ?? 0;
  if (duoGames > 0) {
    body.append(
      sessionBucket(
        t('matches.session.duo'),
        [
          [t('matches.bgGames'), String(duoGames)],
          [t('matches.bgAvgPlace'), s.bgDuoAvgPlace != null ? s.bgDuoAvgPlace.toFixed(1) : '—'],
          [t('matches.bgTop2'), pctText(s.bgDuoTop2, duoGames)],
          [t('matches.bgTop1'), pctText(s.bgDuoTop1, duoGames)],
          [t('matches.session.ratingDelta'), signedDelta(s.bgDuoRatingDelta)],
        ],
        s.bgDuoPlaces,
        2,
      ),
    );
  }
}
