/**
 * 图表：职业/先后手/时长柱状、战棋总览与英雄表、月度趋势与连胜、段位折线。
 */
import { t, fmt, fmtPlural } from '../shared/i18n.js';
import { rankText } from '../ui/rankText.js';
import { tEnum, wrTone } from '../shared/format.js';
import { setTip, setTipKv } from '../ui/tip.js';
import { SAMPLE_MIN, icon, placeShape, q, wrShape } from './ui.js';
import { isBattlegroundsType, matchRankScore } from '../../../shared/matches.js';
import { host, st } from './state.js';
import { buildSparkline } from './sparkline.js';
import { buildPlaceWall, renderBgDuoOverview, renderBgRatingCurves } from './bgInsights.js';
import {
  bgBestPlace,
  bgPlaceHeadline,
  type BgPlaceHeadline,
} from '../../../shared/matchInsights.js';

/** MatchRecord.rank 的结构（src/shared/types.RankMedal）；types.d.ts 未导出全局名，这里按结构复述 */
type MatchRankMedal = NonNullable<MatchRecord['rank']>;

/** 单行条形统计（§5.5 / §8）：label 104（min 56） + track 6 + text 按本卡最长数值定宽 tabular 右 + 形状（D2-11 / IR-E2-02 / IR-E2-02-r1：列线在 .bar-stats 容器上，行走 subgrid） */
function appendBarRow(
  container: HTMLElement,
  label: string,
  wl: { w: number; l: number; rate: number; total: number },
  klass?: string,
): void {
  const { w, l, rate, total } = wl;
  const row = document.createElement('div');
  row.className = 'bar-row';
  const lab = document.createElement('div');
  lab.className = 'bar-label';
  if (klass && klass !== '_') {
    const tile = document.createElement('span');
    tile.className = 'klass-tile sm';
    tile.dataset.klass = klass.toUpperCase();
    tile.setAttribute('aria-hidden', 'true');
    lab.append(tile);
  }
  const labelText = document.createElement('span');
  labelText.textContent = label;
  lab.append(labelText);
  const track = document.createElement('div');
  track.className = 'bar-track';
  const fill = document.createElement('div');
  fill.className = `bar-fill ${wrTone(rate)}`;
  fill.style.width = `${rate}%`;
  track.append(fill);
  const text = document.createElement('div');
  // 形状是主通道、颜色是副通道（§3.8）：▲ / ● / ▼ 紧跟数字
  text.className = `bar-text shape ${wrShape(rate)} ${wrTone(rate)}`;
  text.textContent = fmt('matches.barLine', { w, l, rate });
  row.append(lab, track, text);
  // [FIX] IR-E2-12：.bar-row 是 .bar-stats 三列栅格（minmax(56,104)/minmax(32,1fr)/max-content）的 subgrid
  //（下限留给四宫格 ≥1100 四列时的窄卡片，IR-E2-02 / -r1）；样本量不另占一格，进 tooltip（§5.5 四宫格示例无 ○）
  const rows: [string, string][] = [
    [t('matches.filter.won'), String(w)],
    [t('matches.filter.lost'), String(l)],
    [t('matches.metric.winrate'), `${rate}%`],
  ];
  if (total > 0 && total < SAMPLE_MIN)
    rows.push([t('state.lowSample'), fmt('state.sampleN', { n: total })]);
  setTipKv(row, rows, label);
  container.append(row);
}

function appendNoStats(container: HTMLElement): void {
  const hint = document.createElement('p');
  hint.className = 'hint';
  hint.textContent = t('matches.noStats');
  container.append(hint);
}

/** 按时长桶的固定顺序（短 / 中 / 长，口径同 shared/matches.matchDurationBucket） */
const DURATION_ORDER: readonly string[] = ['short', 'mid', 'long'];

/** 把按时长分的桶排成 短 / 中 / 长（其余未知键按原序跟在后面）；只重排，不增删 */
function durationOrdered<T>(groups: Record<string, T>): Record<string, T> {
  const out: Record<string, T> = {};
  for (const key of DURATION_ORDER) if (key in groups) out[key] = groups[key]!;
  for (const [key, value] of Object.entries(groups)) if (!(key in out)) out[key] = value;
  return out;
}

/**
 * 桶直出的横条榜（卡组库对阵分布也用它）：调用方手里已经是 { w, l, tied, total }，
 * 不必先摊成 n 条假记录再数一遍——一套 2000 局的卡组会摊出 2000 个一次性对象。
 * 缺省按局数降序；`keepOrder` 时照调用方给的键序（归档概览的按月列表按时间排，r6-archive）。
 */
export function renderBarSummary(
  container: HTMLElement,
  groups: Record<string, MatchSummaryBucket>,
  labelOf: (key: string) => string,
  klassOf?: (key: string) => string | undefined,
  keepOrder = false,
): void {
  if (!container) return;
  container.innerHTML = '';
  // 摘要到了：撤掉加载骨架留下的忙碌标记（IR2-A-01）
  container.removeAttribute('aria-busy');
  const entries = Object.entries(groups);
  if (!keepOrder) entries.sort((a, b) => b[1].total - a[1].total);
  if (!entries.length) {
    appendNoStats(container);
    return;
  }
  for (const [key, bucket] of entries) {
    const decided = bucket.w + bucket.l;
    const rate = decided ? Math.round((bucket.w / decided) * 100) : 0;
    appendBarRow(
      container,
      labelOf(key),
      {
        w: bucket.w,
        l: bucket.l,
        rate,
        total: bucket.total,
      },
      klassOf?.(key),
    );
  }
}

/** 摘要缺席时指标卡 / 四宫格的说明文案（IR2-A-01）：请求在途写「加载中」，失败退避中写「暂不可用」 */
function summaryPendingText(failed: boolean): string {
  return t(failed ? 'matches.summaryUnavailable' : 'matches.summaryLoading');
}

/**
 * 摘要缺席时的统计块占位（IR2-A-01）：加载中给三行骨架（容器 `aria-busy`），失败给一行说明。
 * `skeleton = false` 时加载中也写一行说明（趋势柱图是横排的列容器，骨架行放不进去）。
 */
function fillStatsPending(box: HTMLElement, failed: boolean, skeleton = true): void {
  box.innerHTML = '';
  if (failed) box.removeAttribute('aria-busy');
  else box.setAttribute('aria-busy', 'true');
  if (failed || !skeleton) {
    const hint = document.createElement('p');
    hint.className = 'hint';
    hint.textContent = summaryPendingText(failed);
    box.append(hint);
    return;
  }
  for (let i = 0; i < 3; i++) {
    const row = document.createElement('div');
    row.className = 'skel-row';
    row.setAttribute('aria-hidden', 'true');
    box.append(row);
  }
}

/**
 * 摘要缺席（请求在途 / 失败退避中）时的指标卡③④ 与图表（IR2-A-01 / IR2-C-03）。
 *
 * 不在「已加载页」上现算任何汇总：本地缓存只是最近 200 × 已翻页数局（上限 2000），与 Rust
 * 全量摘要口径、输入域都不同，界面又没有任何「局部」标示；连胜回退还把「结果」筛选算了进去
 *（筛「只看负」先闪出「连败 = 已加载败局数」，C-03）。改为：连胜 / 战棋场均写「—」带加载态，
 * 四宫格与趋势柱给骨架（失败时一行「统计暂不可用」），战棋统计卡收起。段位折线本来就是逐局
 * 序列（标明「显示最近 n 局」），照常按已加载记录画。
 */
function renderChartsPending(
  recs: MatchRecord[],
  failed: boolean,
  trendCard: HTMLElement | null,
  statsGrid: HTMLElement | null,
): void {
  const note = summaryPendingText(failed);
  const streakN = q('#matches-streak-n');
  const streakBadge = q('#matches-streak');
  if (streakN && streakBadge) {
    renderStreakMetric(streakN, streakBadge, null);
    streakN.classList.add('loading');
    setTip(streakN, note);
  }
  renderBgAvgMetric(null);
  const bgAvg = q('#matches-bg-avg');
  if (bgAvg) {
    bgAvg.classList.add('loading');
    setTip(bgAvg, note);
  }
  (host.$('#matches-bg-stats') as HTMLElement | null)?.classList.add('hidden');
  // 已加载页里有非战棋局才留着趋势卡 / 四宫格的位置（骨架），摘要一到不整页跳动；
  // 只有战棋局（或还没有记录）时与「摘要 total = 0」一样收起
  const hasConstructed = recs.some((m) => !isBattlegroundsType(m.gameType));
  if (trendCard) trendCard.style.display = hasConstructed ? '' : 'none';
  if (statsGrid) statsGrid.style.display = hasConstructed ? '' : 'none';
  if (!hasConstructed) return;
  for (const sel of [
    '#stats-by-class',
    '#stats-vs-class',
    '#stats-by-coin',
    '#stats-by-duration',
  ]) {
    const box = host.$(sel) as HTMLElement | null;
    if (box) fillStatsPending(box, failed);
  }
  const chart = q('#matches-trend-chart');
  if (chart) {
    fillStatsPending(chart, failed, false);
    chart.removeAttribute('role');
    chart.removeAttribute('aria-label');
    q('#matches-trend-ticks')?.replaceChildren();
  }
  renderRankSparkline(recs);
}

/**
 * 指标卡③④、四宫格、趋势与战棋统计。**摘要是唯一数据源**（IR2-A-01）：缺席时走
 * [`renderChartsPending`] 的骨架，不再按已加载记录现算。`opts.failed`：摘要请求失败、退避重试中。
 */
export function renderMatchCharts(
  recs: MatchRecord[],
  summary?: MatchSummary,
  opts: { failed?: boolean } = {},
): void {
  // 0 记录：整体隐藏趋势/职业图表空壳，避免只剩标题框
  const trendCard = document.querySelector('.matches-trend') as HTMLElement | null;
  const statsGrid = document.querySelector('.stats-grid') as HTMLElement | null;
  if (!summary) {
    renderChartsPending(recs, opts.failed === true, trendCard, statsGrid);
    return;
  }
  // IR-H2-04（用户拍板：战棋拆出总胜负）：趋势 / 连胜 / 分职业 / 对阵职业 / 先后手 / 按时长只算非战棋局
  //（宿主摘要的 total 已不含战棋）；只有战棋局或筛到「只看战棋」时这两块整体隐藏，
  // 战棋看指标卡④ 与战棋统计卡
  if (!summary.total) {
    if (trendCard) trendCard.style.display = 'none';
    if (statsGrid) statsGrid.style.display = 'none';
    // 趋势卡整块隐藏，但指标卡③④ 还在页面上：写空值态而不是留旧值
    const streakN = q('#matches-streak-n');
    const streakBadge = q('#matches-streak');
    if (streakN && streakBadge) renderStreakMetric(streakN, streakBadge, null);
    renderBgStats(recs, summary);
    return;
  }
  if (trendCard) trendCard.style.display = '';
  if (statsGrid) statsGrid.style.display = '';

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
  renderBarSummary(host.$('#stats-by-class'), summary.byClass, labelClass, (key) => key);
  renderBarSummary(host.$('#stats-vs-class'), summary.vsClass, labelClass, (key) => key);
  renderBarSummary(host.$('#stats-by-coin'), summary.byCoin ?? {}, labelCoin);
  // 时长是有序类别：固定按 短 / 中 / 长 排，不按样本数（IR2-E-25：原先显示成「5–15 / >15 / <5」）
  renderBarSummary(
    host.$('#stats-by-duration'),
    durationOrdered(summary.byDuration ?? {}),
    labelDuration,
    undefined,
    true,
  );
  renderMatchTrend(recs, summary);
  renderBgStats(recs, summary);
}

export function isBattlegroundsMatch(m: MatchRecord): boolean {
  return isBattlegroundsType(m.gameType);
}

/** 战棋名次指标的副行「前四率 67% · 3 局」（Duo 写前二率）：指标卡④ 与分享图共用（IR-H2-04） */
export function bgHeadlineSub(head: BgPlaceHeadline): string {
  const vars = { rate: head.rate };
  return head.duo
    ? fmtPlural('matches.bgAvgSubDuo', head.n, vars)
    : fmtPlural('matches.bgAvgSub', head.n, vars);
}

/**
 * 指标卡④ 战棋场均名次（§5.5）。无战棋数据写「—」+ `.value.empty`，
 * **不再 display:none**：四格指标卡不能塌成三格。
 *
 * IR-H2-04：战棋拆出总胜负后，这一格就是战棋在指标行里的唯一出口——副行补「前四率 · 样本局数」
 *（只打 Duo 时写 Duo 场均与前二率），与胜率格的胜负口径分开。
 */
function renderBgAvgMetric(head: BgPlaceHeadline | null): void {
  const el = q('#matches-bg-avg');
  const sub = q('#matches-bg-avg-sub');
  if (sub) sub.textContent = head ? bgHeadlineSub(head) : '';
  if (!el) return;
  el.replaceChildren();
  if (!head) {
    el.className = 'value empty';
    el.textContent = '—';
    setTip(el, '');
    return;
  }
  // ≤3.5 ok / ≥5 err / 其余中（§3.6）
  el.className = `value shape ${placeShape(head.avg)}`;
  el.textContent = head.avg.toFixed(1);
  setTip(el, t(head.duo ? 'matches.bgAvgPlaceDuo' : 'matches.bgAvgPlace'));
}

/**
 * IR2-E-23（用户裁决）：范围里只有战棋局（只打战棋，或筛到战棋 / Duo）时，顶部四格换成战棋口径——
 * 局数 / 平均名次 / 前四率 / 最佳名次；只打 Duo 时按 Duo 桶（Duo 局数 / 平均名次 / 前二率 / 最佳名次）。
 * 构筑四格（此时恒「—」）由 appMatches 收起，两行同一位置、二选一；原型对阵块照旧收起。
 *
 * 只读摘要（IR2-A-01，不按已加载记录现算）：`summary` 为 null（摘要缺席 / 范围里有构筑局 / 首拉失败）
 * 时整行收起。两桶都有局时看单人桶（按 `solo.games > 0`），局数副行注明另有多少局 Duo，不让它们从
 * 首屏消失。**边界与指标卡④、分享图的 `bgPlaceHeadline` 不完全同一**：`bgPlaceHeadline` 按
 * `solo.placeN > 0` 选单人（IR2-accept-r7 §2-1）——单人桶「有局但都没记到名次」且 Duo 桶已有名次时，
 * 这里仍显示单人口径而分享图取 Duo，极少见、不影响 IR2-E-23 裁决落地。
 */
export function renderBgOnlyMetrics(summary: MatchSummary | null): void {
  const row = q('#matches-bg-metrics');
  if (!row) return;
  const solo = summary?.bg;
  const duoBucket = summary?.bgDuo;
  const duo = !(solo && solo.games > 0);
  const bucket = duo ? duoBucket : solo;
  if (!bucket || !(bucket.games > 0)) {
    row.classList.add('hidden');
    return;
  }
  row.classList.remove('hidden');
  // 标签随桶换：data-i18n 一起改，切语言时 applyI18nAttrs 按当前口径重写
  const setLabel = (sel: string, key: string): void => {
    const el = q(sel);
    if (!el) return;
    el.dataset.i18n = key;
    el.textContent = t(key);
  };
  setLabel(
    '#matches-bgm-games-label',
    duo ? 'matches.metric.bgDuoGames' : 'matches.metric.bgGames',
  );
  setLabel('#matches-bgm-rate-label', duo ? 'matches.bgTop2' : 'matches.bgTop4');

  const games = q('#matches-bgm-games');
  if (games) {
    games.className = 'value';
    games.textContent = String(bucket.games);
  }
  const gamesSub = q('#matches-bgm-games-sub');
  const duoExtra = duo ? 0 : (duoBucket?.games ?? 0);
  if (gamesSub)
    gamesSub.textContent = duoExtra > 0 ? fmtPlural('matches.metric.bgDuoExtra', duoExtra) : '';

  const n = bucket.placeN;
  const avgEl = q('#matches-bgm-avg');
  if (avgEl) {
    if (n > 0) {
      const avg = bucket.placeSum / n;
      avgEl.className = `value shape ${placeShape(avg)}`;
      avgEl.textContent = avg.toFixed(1);
    } else {
      avgEl.className = 'value empty';
      avgEl.textContent = '—';
    }
    setTip(avgEl, n > 0 ? t(duo ? 'matches.bgAvgPlaceDuo' : 'matches.bgAvgPlace') : '');
  }
  const rateEl = q('#matches-bgm-rate');
  if (rateEl) {
    // 单人前四率 / Duo 前二率（Duo 以前二为胜，B3-11 / IR-B-06）
    const top = duo ? (bucket.top2 ?? 0) : bucket.top4;
    rateEl.className = n > 0 ? 'value' : 'value empty';
    rateEl.textContent = n > 0 ? `${Math.round((top / n) * 100)}%` : '—';
  }
  const bestEl = q('#matches-bgm-best');
  if (bestEl) {
    const best = bgBestPlace(bucket);
    bestEl.className = best != null ? 'value' : 'value empty';
    bestEl.textContent = best != null ? String(best) : '—';
  }
}

/**
 * 战棋总览 + 按英雄表现；无战棋局或筛到非战棋模式时隐藏（指标卡④ 仍写空值态）。
 * 单人 / Duo 两桶（B3-11）、名次墙、英雄表全部只读摘要（IR2-A-01）；MMR 曲线是逐局序列，按已加载记录画。
 */
function renderBgStats(filtered: MatchRecord[], summary: MatchSummary): void {
  const wrap = host.$('#matches-bg-stats') as HTMLElement | null;
  const mode = (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '';
  const allBgRecs = filtered.filter(isBattlegroundsMatch);
  const bgSummary: MatchSummary['bg'] | undefined = summary.bg;
  const bgGames = bgSummary?.games ?? 0;
  const duoBucket = summary.bgDuo;
  const duoGames = duoBucket?.games ?? 0;
  const modeIsNonBg = !!mode && !isBattlegroundsType(mode); // bgStatsShouldShow
  const n = bgSummary?.placeN ?? 0;
  const placeSum = bgSummary?.placeSum ?? 0;
  const avgPlace = n ? placeSum / n : 0;
  const top4 = bgSummary?.top4 ?? 0;
  const top1 = bgSummary?.top1 ?? 0;
  // 指标卡④：有单人局写单人场均；只打 Duo 时写 Duo 场均（提示里注明，IR-B-06），不再恒「—」；
  // IR-H2-04：副行带前四率（Duo 前二率）与样本局数
  renderBgAvgMetric(
    modeIsNonBg ? null : bgPlaceHeadline({ placeN: n, placeSum, top4 }, duoBucket ?? null),
  );
  if (!wrap) return;
  // 显隐走 .hidden 类：初始态写在 HTML 的 class 上（CSP 去掉 'unsafe-inline' 后不再有内联 style，D1-19）
  if ((!bgGames && !duoGames) || modeIsNonBg) {
    wrap.classList.add('hidden');
    return;
  }
  wrap.classList.remove('hidden');
  // WP-4B：Duo 汇总（B3-11 已进摘要，这里补展示）与单人 / Duo 两条 MMR 曲线（F1-04）
  renderBgDuoOverview(duoBucket);
  renderBgRatingCurves(allBgRecs);

  const pct = (a: number, b: number) => (b ? Math.round((a / b) * 100) : 0); // pctOf

  const overview = host.$('#matches-bg-overview');
  overview.innerHTML = '';
  // IR2-E-23：只打 Duo（单人桶 0 局）时不再先摆一行 0 / — / — / — 的单人四格，Duo 汇总自有一组
  overview.classList.toggle('hidden', !bgGames);
  const stats: [string, string][] = [
    [t('matches.bgGames'), String(bgGames)],
    [t('matches.bgAvgPlace'), n ? avgPlace.toFixed(1) : '—'],
    [t('matches.bgTop4'), n ? `${pct(top4, n)}%` : '—'],
    [t('matches.bgTop1'), n ? `${pct(top1, n)}%` : '—'],
  ];
  for (const [label, value] of bgGames ? stats : []) {
    const cell = document.createElement('div');
    cell.className = 'metric mini';
    const lab = document.createElement('div');
    lab.className = 'label';
    lab.textContent = label;
    const val = document.createElement('div');
    val.className = 'value';
    val.textContent = value;
    cell.append(lab, val);
    overview.append(cell);
  }

  // 名次墙：只读摘要的全量 places（IR2-A-01：不再退回本地已加载记录）
  const summaryPlaces = bgSummary?.places;
  const wallCounts =
    Array.isArray(summaryPlaces) && summaryPlaces.length === 8
      ? summaryPlaces.map((n) => Math.max(0, n))
      : [];
  if (wallCounts.some((n) => n > 0)) {
    // 与「今日会话」同一份名次墙（IR2-E-17）：单人第 5–8 名挂 .bottom（红柱），两处口径一致
    const wall = buildPlaceWall(wallCounts, 4);
    overview.append(wall);
  }

  // IR-B-06-r1：单人英雄表只在有单人局时才出现——只打 Duo 时这里应整体隐藏，
  // 不留一张空表头 + 「暂无统计数据」（Duo 有自己的一张表，见 #matches-bg-duo-heroes）。
  // 隐藏时也把上一次渲染留下的行清掉，切换筛选（有单人局 → 只打 Duo）不留陈旧行。
  const heroWrap = host.$('#matches-bg-heroes-wrap') as HTMLElement | null;
  if (!bgGames) {
    heroWrap?.classList.add('hidden');
    const staleBody = host.$('#matches-bg-heroes-body') as HTMLElement | null;
    if (staleBody) staleBody.innerHTML = '';
    return;
  }
  heroWrap?.classList.remove('hidden');

  // 按英雄（摘要已按基础英雄聚合，B3-10）
  const heroBody = host.$('#matches-bg-heroes-body');
  heroBody.innerHTML = '';
  const heroes: MatchSummary['bg']['heroes'] = bgSummary?.heroes ?? {};
  const rows = Object.entries(heroes)
    .map(([cardId, hero]) => ({
      cardId,
      name: hero.name,
      games: hero.games,
      placeN: hero.placeN,
      placeSum: hero.placeSum,
      top4: hero.top4,
      top1: hero.top1,
    }))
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
      setTip(td, text);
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

/**
 * 图例（§5.5）：三个 8px 方块 + 文字，颜色**必须**与柱子实际色一致。
 * 方块底色 CSS 没给（`.chart .legend i` 只定尺寸），这里按 token 写行内色。
 */
/**
 * 趋势图纵轴刻度（UI-12）：纵轴是**场次**，所以中间刻度写 round(max/2) 而不是「50%」，
 * 并按该值的真实比例定位（max 为奇数时 round 后不在正中）。max 太小导致中值与两端重合时省掉。
 * @returns [frac, 文本]，frac 0 = 柱图顶（max）、1 = 底（0）
 */
export function trendTicks(maxN: number): [number, string][] {
  const max = Math.max(1, Math.round(maxN));
  const mid = Math.round(max / 2);
  const ticks: [number, string][] = [[0, String(max)]];
  if (mid > 0 && mid < max) ticks.push([1 - mid / max, String(mid)]);
  ticks.push([1, '0']);
  return ticks;
}

/**
 * 底轴 + 网格线 + 0 / 中值 / max 标签（§5.5 / §8）。
 * 网格线绝对定位挂在柱图容器上（脱离 flex 流，不影响柱子排布）；
 * 底轴由 `#matches-trend-axis` 的 `.axis` border-top 画。
 */
function renderTrendGrid(chart: HTMLElement, maxN: number): void {
  chart.style.position = 'relative';
  const ticks = trendTicks(maxN);
  for (const [frac] of ticks) {
    const line = document.createElement('div');
    line.className = 'grid-line';
    line.setAttribute('aria-hidden', 'true');
    line.style.position = 'absolute';
    line.style.left = '0';
    line.style.right = '0';
    line.style.top = `${frac * 100}%`;
    chart.append(line);
  }
  // 刻度是 y 轴值标签，必须和网格线同一个坐标系，所以挂进柱图容器里按同一 frac 定位。
  // 柱图每次渲染都 innerHTML = ''，HTML 里那个 #matches-trend-ticks 第一次会被搬进来、
  // 之后被清掉 —— 所以这里「找不到就重建」，两种情形都成立。
  let tickHost = document.getElementById('matches-trend-ticks');
  if (!tickHost) {
    tickHost = document.createElement('div');
    tickHost.id = 'matches-trend-ticks';
    tickHost.className = 'chart-ticks';
    tickHost.setAttribute('aria-hidden', 'true');
  }
  tickHost.replaceChildren();
  for (const [frac, text] of ticks) {
    const tick = document.createElement('span');
    tick.className = 'tick';
    tick.style.top = `${frac * 100}%`;
    tick.textContent = text;
    tickHost.append(tick);
  }
  chart.append(tickHost);
}

/**
 * 连胜 / 连败指标卡（§5.5 指标卡③，D2-30 #5）：大数与同排「场次」「战棋场均」一致，
 * `.pill.ok/.err` 胶囊降为副行（`i-ok-f`）；无连胜写空值态「—」，胶囊隐藏。
 */
function renderStreakMetric(
  numEl: HTMLElement,
  badgeEl: HTMLElement,
  streak: { kind: string; n: number } | null,
): void {
  badgeEl.replaceChildren();
  if (!streak) {
    numEl.className = 'value empty';
    numEl.textContent = '—';
    setTip(numEl, '');
    badgeEl.className = 'sub streak-badge hidden';
    return;
  }
  const won = streak.kind === 'WON';
  numEl.className = 'value';
  numEl.textContent = String(streak.n);
  setTip(numEl, fmt(won ? 'matches.streakWin' : 'matches.streakLoss', { n: streak.n }));
  // .pill.ok/.err 走 --st-* 六态；保留 .streak-badge.win/.loss 兼容旧规则。
  // 胶囊只说方向（连胜 / 连败），不再复述大数（IR2-E-25：大数「1」下面又挂一枚「连胜 1」）
  badgeEl.className = `sub pill ${won ? 'ok' : 'err'} streak-badge ${won ? 'win' : 'loss'}`;
  badgeEl.append(icon(won ? 'i-ok-f' : 'i-err-f', 'ic sm f'));
  const text = document.createElement('span');
  text.textContent = t(won ? 'matches.streakDirWin' : 'matches.streakDirLoss');
  badgeEl.append(text);
}

/**
 * 按月柱状趋势：柱高=场次，柱内绿/平/红比例=胜负构成。
 * IR-H2-04：月份与连胜只算非战棋局（摘要同口径）；段位折线照常吃全部已加载记录。
 * IR2-A-01 / C-03：月份与连胜只读摘要（摘要缺席走骨架，见 renderChartsPending）。
 */
function renderMatchTrend(recs: MatchRecord[], summary: MatchSummary): void {
  const chart = q('#matches-trend-chart');
  const streakN = q('#matches-streak-n');
  const streakBadge = q('#matches-streak');
  // 连胜只认摘要：Rust 摘要剔除「结果」筛选与战棋，缺省 = 非战棋局里没有连串（C-03）
  const streak = summary.streak ? { kind: summary.streak.result, n: summary.streak.count } : null;
  // 连胜指标卡不依赖柱图节点是否存在（独立面板窗可能只有指标卡）
  if (streakN && streakBadge) renderStreakMetric(streakN, streakBadge, streak);
  if (!chart) return;
  chart.innerHTML = '';
  chart.removeAttribute('aria-busy');
  // 空态 / 重建：上一轮的文字替代作废，有数据时在末尾重写
  chart.removeAttribute('role');
  chart.removeAttribute('aria-label');

  const months = Object.keys(summary.months).sort();
  if (!months.length) {
    appendNoStats(chart);
    q('#matches-trend-ticks')?.replaceChildren();
    return;
  }

  const maxN = Math.max(...months.map((key) => summary.months[key]?.total ?? 0), 1);
  let lastYear = '';
  /** 图表的文字替代（UI-17）：每月一句「2026-08：47场 59%」，读屏整段念 */
  const ariaParts: string[] = [];
  for (const ym of months) {
    const bucket = summary.months[ym];
    const w = bucket?.w ?? 0;
    const l = bucket?.l ?? 0;
    const tied = bucket?.tied ?? 0;
    const total = bucket?.total ?? 0;
    const decided = w + l;
    const rate = decided ? Math.round((w / decided) * 100) : 0;
    const col = document.createElement('div');
    col.className = 'trend-col';
    const monthText = fmtPlural('matches.monthBar', total, { ym, rate });
    setTip(col, monthText);
    ariaParts.push(monthText);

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
    // 月 MM；跨年首月补「'26」（§5.5）
    const year = ym.slice(0, 4);
    lab.textContent =
      lastYear && year !== lastYear ? `${ym.slice(5)} '${year.slice(2)}` : ym.slice(5);
    lastYear = year;

    col.append(bar, lab);
    chart.append(col);
  }
  renderTrendGrid(chart, maxN);
  chart.setAttribute('role', 'img');
  chart.setAttribute('aria-label', fmt('matches.trendAria', { list: ariaParts.join(' · ') }));
  renderRankSparkline(recs);
}

/** 段位标注（§5.5「钻石 5」）：传说名次与五段段位都按 locale 拼（D1-20，此前普通段位留空） */
function rankEndLabel(rank: MatchRankMedal | undefined): string {
  return rankText(rank);
}

/**
 * 这条记录的段位能不能进段位折线（IR2-I-02）：只认天梯（`GT_RANKED`）的标准 / 狂野局。
 * 宿主新落库的记录只有这两类带段位；旧记录里竞技场 / 休闲 / 乱斗 / 好友局与幻变 / 经典天梯
 * 带的是「当时的标准 / 狂野天梯徽章」，读侧一并滤掉。缺赛制的旧记录判不出档，照旧保留。
 */
function rankPointEligible(m: MatchRecord): boolean {
  if (!m.rank || m.gameType !== 'GT_RANKED') return false;
  return m.formatType == null || m.formatType === 'FT_STANDARD' || m.formatType === 'FT_WILD';
}

function renderRankSparkline(recs: MatchRecord[]): void {
  const chartEl = q('#matches-rank-chart');
  if (!chartEl) return;
  chartEl.innerHTML = '';
  const all = recs
    .filter(rankPointEligible)
    .sort((a, b) => a.ts - b.ts)
    .map((m) => ({
      ts: m.ts,
      score: matchRankScore(m.rank),
      rank: m.rank,
      format: m.formatType ?? '',
    }))
    .filter(
      (p): p is { ts: number; score: number; rank: MatchRankMedal; format: string } =>
        p.score != null,
    );
  // IR-E-10：标准局记标准段位、狂野局记狂野段位，混在一条线上就是两条天梯交错的锯齿、
  // 末点标注的也只是最后一局那条天梯。只画最近一局所在赛制，其余局数在下面一行说明（按「赛制」筛选可看各自曲线）
  const latestFormat = all.length ? all[all.length - 1]!.format : '';
  const byFormat = new Map<string, typeof all>();
  for (const p of all) {
    const list = byFormat.get(p.format);
    if (list) list.push(p);
    else byFormat.set(p.format, [p]);
  }
  // IR-E-10-r1：最近一局所在赛制点数不足 2（一直打标准、刚打了 1 局狂野）时整块消失、也没有说明——
  // 改画上一个点数够的赛制（各赛制按自己最近一局的时间倒序，取第一个 ≥2 点的），说明行写明画的是
  // 哪个赛制、为什么不是最近一局那个。选「改画」而不是「留卡片 + 一行说明」：用户最常见的就是主打
  // 一个赛制、偶尔换一局，隐藏会让主赛制的走势无故消失；所有赛制都不足 2 点才真的没有线可画。
  let format = latestFormat;
  if ((byFormat.get(latestFormat)?.length ?? 0) < 2) {
    const lastTs = (list: typeof all): number => list[list.length - 1]!.ts;
    const fallback = [...byFormat.entries()]
      .filter(([, list]) => list.length >= 2)
      .sort((a, b) => lastTs(b[1]) - lastTs(a[1]))[0];
    if (fallback) format = fallback[0];
  }
  const points = byFormat.get(format) ?? [];
  const otherFormats = all.length - points.length;
  if (points.length < 2) {
    chartEl.classList.add('hidden');
    return;
  }
  chartEl.classList.remove('hidden');
  const title = document.createElement('div');
  title.className = 'hint';
  // 段位折线只有本地已加载记录（无服务端全量）：标明样本范围（R-18）
  title.textContent =
    recs.length < st.matchesTotal
      ? `${t('matches.rankTrend')} · ${fmtPlural('matches.showingLatest', st.matchesTotal, { n: recs.length, total: st.matchesTotal })}`
      : t('matches.rankTrend');
  // 折线本体与战棋 MMR 曲线共用一份（appMatches/sparkline.ts，F1-04）
  const label = rankEndLabel(points[points.length - 1]!.rank);
  const wrap = buildSparkline(
    points.map((p) => p.score),
    // 文字替代（UI-17）：点数 + 最近一次段位
    fmtPlural('matches.rankTrendAria', points.length, { last: label || '—' }),
    label,
  );
  chartEl.append(title, wrap);
  if (otherFormats > 0) {
    const note = document.createElement('div');
    note.className = 'hint rank-spark-note';
    const formatName = (ft: string): string => (ft ? tEnum('ft', ft) : t('misc.unknown'));
    note.textContent =
      format === latestFormat
        ? fmtPlural('matches.rankTrendOtherFormats', otherFormats, { format: formatName(format) })
        : fmtPlural('matches.rankTrendFallback', otherFormats, {
            format: formatName(format),
            latest: formatName(latestFormat),
          });
    chartEl.append(note);
  }
}
