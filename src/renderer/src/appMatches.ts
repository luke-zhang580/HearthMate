/**
 * 主窗战绩页入口：初始化 / 整表重建 / 分页拉取 / 事件绑定。
 * 分节在 ./appMatches/：state（共享状态）、filters、charts、share、fingerprint、replay、detail、io、paging。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, fmtPlural } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { preserveScrollTop, btnLabel } from './shared/dom.js';
import { tEnum, fmtTime, fmtDuration, wrTone } from './shared/format.js';
import { setTip } from './ui/tip.js';
import {
  MATCH_CACHE_MAX,
  MATCH_PAGE_SIZE,
  dropReplayCursor,
  invalidateMatchSummaryReq,
  matchesCanLoadOlder,
  matchesTotalFromPage,
  mergeRefreshedMatchPage,
  replayArrowTarget,
} from '../../shared/matches.js';
import { summaryBgGames } from '../../shared/matchInsights.js';
import { host, st, hooks, setHost, type AppMatchesHost } from './appMatches/state.js';
import {
  matchRecordKey,
  filteredMatches,
  matchFilterQuery,
  matchFilterKey,
  cancelMatchSummaryRetry,
  includeArchivedSelected,
  readyMatchSummary,
  matchSummaryFailed,
  refreshMatchSummary,
  refreshMatchFilters,
} from './appMatches/filters.js';
import {
  renderBgOnlyMetrics,
  renderMatchCharts,
  isBattlegroundsMatch,
} from './appMatches/charts.js';
import {
  matchesBaseFpInput,
  matchesContentFp,
  syncMatchesRenderedFp,
} from './appMatches/fingerprint.js';
import {
  stopMatchReplayPlay,
  applyMatchReplayDom,
  setMatchReplayStep,
} from './appMatches/replay.js';
import { renderMatchDetailRow, matchTableColCount } from './appMatches/detail.js';
import {
  SAMPLE_MIN,
  anyFilterActive,
  clearMatchFilterControls,
  fillSkeletonRows,
  icon,
  matchesLoading,
  moreFilterActiveCount,
  placeResultClass,
  q,
  resultClass,
  sampleMark,
  setMatchesLoading,
  wrShape,
} from './appMatches/ui.js';
import { bindMatchesIoButtons } from './appMatches/io.js';
import { renderMulliganStats } from './appMatches/mulligan.js';
import { renderSessionReview } from './appMatches/bgInsights.js';
import { bindMatchesMoreButton } from './appMatches/paging.js';
import {
  bindArchetypeMatrix,
  refreshArchetypeMatrix,
  renderArchetypeMatrix,
} from './appMatches/archetypeMatrix.js';
import { refreshArchiveSummary, renderArchiveOverview } from './appMatches/archiveOverview.js';

export type { AppMatchesHost } from './appMatches/state.js';
export { filteredMatches, wlOf } from './appMatches/filters.js';
export { renderBarSummary } from './appMatches/charts.js';

export function initAppMatches(h: AppMatchesHost): void {
  setHost(h);
}

export function getMatchesRev(): number {
  return st.matchesRev;
}

export function getMatchesCache(): MatchRecord[] {
  return st.matchesCache;
}

/** 当前摘要对应的筛选键（卡组页对阵分布指纹用；R-15） */
export function getMatchesSummaryKey(): string {
  return st.matchesSummaryKey;
}

/**
 * 当前筛选的摘要是否已到（IR2-A-01）：分享图只画摘要（全量口径），摘要就绪前「分享」按钮禁用，
 * 免得把已加载页的局部数字当全量写进图里。
 */
export function matchesSummaryReady(): boolean {
  return readyMatchSummary() != null;
}

export function onStreamerMatchesOptimistic(): void {
  st.matchesFetchSeq++;
  st.matchesKey = '';
  st.matchesCache = [];
  st.matchesCacheStreamerMode = true;
  st.matchesRev++;
  renderMatches();
}

export function onStreamerMatchesRollback(): void {
  st.matchesCacheStreamerMode = null;
  st.matchesKey = '';
}

/** 焦点是否在战绩笔记 textarea 内（编辑中跳过整表重建） */
function matchNoteEditing(): boolean {
  const ae = document.activeElement;
  return ae instanceof HTMLTextAreaElement && ae.classList.contains('match-note');
}

export function renderMatches(): void {
  if (!liveState()) return;
  // WP-4A（PR-02）：原型对阵矩阵自带数据与指纹（按钮态跟云统计开关、行名跟语言），
  // 放在整表指纹早退之前——开关云统计不改整表指纹，按钮也得跟着变
  renderArchetypeMatrix();
  // 今日会话回顾（F1-04）按自己的指纹更新：会话随落库 / 开关变化，不进战绩表指纹
  renderSessionReview();
  // 归档概览（r6-archive）同样自带指纹：只描述归档本身，不随筛选 / 「含归档」变
  renderArchiveOverview();
  // 指纹含 replay 游标：整表重建（筛选/展开/rev）按当前步进画时间轴。
  // 回放 tick / 单步走 applyMatchReplayDom 并 syncMatchesReplayFp，避免步进把整表标 dirty。
  const fp = matchesContentFp();
  if (fp === st.lastMatchesFp) return;
  // 笔记编辑中：跳过整表重建，保住焦点/光标与未保存草稿；fp 不落盘，blur 保存后兜底补渲染
  if (matchNoteEditing()) return;
  st.lastMatchesFp = fp;
  st.lastMatchesBaseFp = contentFp(matchesBaseFpInput());
  // 重建会瞬时清空整表使 #content 滚动位置钳到 0：重建前后保持（P2-15a）
  preserveScrollTop(host.$('#content'), renderMatchesContent);
  host.reconcileMainCardPop();
}

/**
 * 空态：两份 `data-variant` 容器按「有没有筛选」切换（§5.5）。
 * 旧 HTML 没有变体容器时退回单行文案（铁律 5）。
 */
function renderMatchesEmpty(hide: boolean): void {
  const empty = q('#matches-empty');
  if (!empty) return;
  empty.style.display = hide ? 'none' : '';
  const filteredVariant = empty.querySelector<HTMLElement>('[data-variant="filtered"]');
  const noneVariant = empty.querySelector<HTMLElement>('[data-variant="none"]');
  if (!filteredVariant || !noneVariant) {
    empty.textContent = st.matchesCache.length ? t('matches.emptyFiltered') : t('matches.empty'); // matchesEmptyKey
    return;
  }
  // 拉取失败且手上没有记录（IR-E-14）：错误空态 +「重试」，压过另外两份
  const errorVariant = empty.querySelector<HTMLElement>('[data-variant="error"]');
  const failed = !!errorVariant && st.matchesLoadError && st.matchesCache.length === 0;
  errorVariant?.classList.toggle('hidden', !failed);
  // 缓存里有记录却筛没了，或十个控件里还有值 —— 都归「筛选筛空了」那一份
  const byFilter = anyFilterActive() || st.matchesCache.length > 0;
  filteredVariant.classList.toggle('hidden', failed || !byFilter);
  noneVariant.classList.toggle('hidden', failed || byFilter);
}

/**
 * 「含归档」旁的归档局数（D4）。主进程只在**未勾选**时顺带回报 archived；勾上之后归档已并入
 * total、不再单独回报，这里沿用上一次问到的数字，免得切换范围时数字一闪一灭。
 */
export function syncArchivedScopeLabel(): void {
  const label = q('#matches-archived-count');
  if (!label) return;
  const n = st.matchesArchived;
  label.textContent = n ? fmt('matches.archivedCount', { n }) : '';
}

/**
 * 统计口径说明的文案键（IR-E-09）：勾上「含归档」后胜率 / 筛选 / 导出 / 分享都含归档，
 * 页顶说明与场次格 tip 不能还写「只算最近 2000 条」。
 */
function matchesScopeHintKey(): string {
  return includeArchivedSelected() ? 'stats.archivedScopeHint' : 'stats.activeScopeHint';
}

/** 页顶口径说明随「含归档」切换（写 data-i18n，换语言时 applyI18n 照新键重翻） */
export function syncMatchesScopeNote(): void {
  const span = q('#matches-scope')?.querySelector<HTMLElement>('span[data-i18n]');
  if (!span) return;
  const key = matchesScopeHintKey();
  if (span.dataset.i18n === key && span.textContent) return;
  span.dataset.i18n = key;
  span.textContent = t(key);
}

/** 「更多筛选 · n」：n = 第二行已激活的筛选数（§5.5） */
function syncFilterMoreLabel(): void {
  const btn = q<HTMLButtonElement>('#btn-filter-more');
  if (!btn) return;
  btnLabel(btn).textContent = fmt('matches.filterMore', { n: moreFilterActiveCount() });
  const more = q('.filter-bar-more');
  if (more) btn.setAttribute('aria-expanded', more.classList.contains('hidden') ? 'false' : 'true');
}

/**
 * 指标卡（§5.5 四格）：胜率大数 + 形状 + 副行战绩、场次 + 范围副行。
 * 连胜与战棋场均名次由 charts.ts 写（数据在那边算）。
 *
 * IR-H2-04（用户拍板：战棋拆出总胜负）：w / l / tied / total 只算非战棋局，`bg` 是同一筛选范围里的
 * 战棋局数。只有战棋局（或筛到「只看战棋」）时胜率格走空态并说明「战棋按名次统计」，场次格写「—」、
 * 副行说明另有 n 局战棋不计入胜负；战棋的场均名次 / 前四率在指标卡④ 与战棋统计卡。
 */
function renderMatchMetrics(wl: {
  w: number;
  l: number;
  tied: number;
  total: number;
  decided: number;
  rate: number;
  shown: number;
  bg: number;
}): void {
  const { w, l, tied, total, decided, rate, bg } = wl;
  const bgOnly = !total && bg > 0;
  const wrEl = q('#winrate');
  if (wrEl) {
    // 大数一位小数（§5.5「56.3%」）；无对局时空值态「—」而不是隐藏
    wrEl.textContent = decided ? `${((w / decided) * 100).toFixed(1)}%` : '—';
    wrEl.className = decided
      ? `value winrate shape ${wrShape(rate)} ${wrTone(rate)}`
      : 'value winrate empty';
    // 完整口径句进 tooltip，副行只留紧凑战绩
    setTip(
      wrEl,
      total
        ? tied
          ? fmt('matches.winrateWithTies', { rate, won: w, lost: l, tied, decided, total })
          : fmtPlural('matches.winrate', decided, { rate, won: w, total: decided })
        : bgOnly
          ? t('matches.bgNoWinrate')
          : '',
    );
  }
  const wrSub = q('#winrate-sub');
  if (wrSub) {
    wrSub.replaceChildren();
    if (total) {
      const record = document.createElement('span');
      record.textContent = tied ? fmtPlural('matches.recordWithTies', tied, { w, l }) : `${w}-${l}`;
      wrSub.append(record);
      // 样本不足：○ +「样本 n」，数值本身不变灰（§4.2）
      if (decided < SAMPLE_MIN) wrSub.append(' ', sampleMark(decided));
    } else if (bgOnly) {
      // 空态说明：不是「没有对局」，是战棋不计胜负
      const note = document.createElement('span');
      note.textContent = t('matches.bgNoWinrate');
      wrSub.append(note);
    }
  }
  const games = q('#matches-games');
  if (games) {
    games.textContent = total ? String(total) : '—';
    games.className = total ? 'value' : 'value empty';
    setTip(games, t(matchesScopeHintKey()));
  }
  const gamesSub = q('#matches-games-sub');
  if (gamesSub) {
    // 有战棋局时副行说明「另有 n 局战棋不计入胜负」（「显示最近 n 场」那句的 n 含战棋行，
    // 与只数非战棋的场次对不上；截断提示仍在表格下方 #matches-cap）
    gamesSub.textContent =
      bg > 0
        ? fmtPlural('matches.gamesExclBg', bg)
        : total
          ? fmtPlural('matches.showingLatest', total, { n: wl.shown, total })
          : '';
  }
}

/**
 * 摘要缺席时的指标卡①②（IR2-A-01）：胜率与场次写「—」并带 `loading` 类，场次副行写
 * 「统计加载中…」/「统计暂不可用，正在重试」；不按已加载记录现算。
 */
function renderMatchMetricsPending(failed: boolean): void {
  const note = t(failed ? 'matches.summaryUnavailable' : 'matches.summaryLoading');
  const wrEl = q('#winrate');
  if (wrEl) {
    wrEl.textContent = '—';
    wrEl.className = 'value winrate empty loading';
    setTip(wrEl, note);
  }
  q('#winrate-sub')?.replaceChildren();
  const games = q('#matches-games');
  if (games) {
    games.textContent = '—';
    games.className = 'value empty loading';
    setTip(games, t(matchesScopeHintKey()));
  }
  const gamesSub = q('#matches-games-sub');
  if (gamesSub) gamesSub.textContent = note;
}

/** 结果列：胜 / 负 / 平永远带字（§3.6）；战棋写名次，第 1 名加星 */
function fillResultCell(td: HTMLTableCellElement, m: MatchRecord, isBg: boolean): void {
  if (isBg && m.bgPlace != null) {
    // Duo 以前二为胜（IR-B-06 / G1c-02）：第 3 / 4 名不再按单人口径染成胜
    td.className = placeResultClass(m.bgPlace, m.gameType);
    if (m.bgPlace === 1) td.append(icon('i-star-f', 'ic sm'));
    td.append(fmt('matches.bgPlace', { n: m.bgPlace }));
    return;
  }
  td.className = resultClass(m.result);
  td.textContent = tEnum('result', m.result);
}

/**
 * 表外部件：筛选栏、空态、指标四宫格、图表、「显示 n / 共 m」与「加载更早」。
 * 与表体分开是为了让展开 / 折叠、加载更早这类局部操作能只刷这一半（U5）。
 * @returns 本轮要显示的记录（已按新→旧排序并截到显示上限）；骨架态返回 null
 */
function renderMatchesChrome(): MatchRecord[] | null {
  refreshMatchFilters();
  syncFilterMoreLabel();
  syncArchivedScopeLabel();
  syncMatchesScopeNote();
  const table = q('#matches-table');
  const clickHint = q('#matches-click-hint');
  const cap = q('#matches-cap');
  const more = q<HTMLButtonElement>('#btn-matches-more');
  const filtered = filteredMatches();
  const recs = [...filtered].reverse();
  const summary = readyMatchSummary();
  const hasRows = recs.length > 0;
  // 筛选变更在途：先出骨架，不闪空态（§5.5 加载态）
  const loading = !hasRows && matchesLoading();
  renderMatchesEmpty(hasRows || loading);
  if (table) table.style.display = hasRows || loading ? '' : 'none';
  if (clickHint) clickHint.style.display = hasRows ? '' : 'none';
  // 「加载更早」：本地还有未显示的，或服务端还有更早且缓存未达上限（D-10 渲染层上限）
  const canLoadOlder = matchesCanLoadOlder(st.matchesCache.length, st.matchesTotal);
  more?.classList.toggle('hidden', recs.length <= st.matchesDisplayLimit && !canLoadOlder);

  // IR-H2-04：总胜负只算非战棋局（摘要同口径）；战棋局数单独带给指标卡与截断提示。
  // IR2-A-01：摘要是唯一数据源——摘要缺席时指标卡写「—」带加载态（失败退避中写「统计暂不可用」），
  // 不再在已加载页（最近 200 × n 局）上现算一套与 Rust 全量摘要口径不同的汇总
  const shown = recs.slice(0, st.matchesDisplayLimit);
  const failed = !summary && matchSummaryFailed();
  if (summary) {
    const { w, l, tied, total } = summary;
    const decided = w + l;
    const rate = decided ? Math.round((w / decided) * 100) : 0;
    const bg = summaryBgGames(summary);
    renderMatchMetrics({ w, l, tied, total, decided, rate, shown: shown.length, bg });
  } else {
    renderMatchMetricsPending(failed);
  }
  // IR2-E-08：首页拉取失败且手上没有记录——页顶出错误横幅 +「重试」（页底战绩卡里的错误空态照旧），
  // 与「无对局」同形的四格「—」指标整行收起，首屏就读得出「读取失败」
  const loadFailed = st.matchesLoadError && st.matchesCache.length === 0;
  q('#matches-load-error')?.classList.toggle('hidden', !loadFailed);
  // IR2-E-23（用户裁决）：范围里只有战棋局（只打战棋，或筛到战棋 / Duo）——构筑四格恒「—」，同一位置
  // 换成战棋四格（局数 / 平均名次 / 前四率 / 最佳名次；只打 Duo 按 Duo 桶：前二率），两行二选一；
  // 原型对阵只统计构筑，照旧收起。
  // IR2-A-01：只认摘要——摘要缺席（在途 / 失败）时不判，构筑四格照常出「—」骨架、战棋四格不出
  const bgOnly = !!summary && !summary.total && summaryBgGames(summary) > 0;
  q('#matches-metrics')?.classList.toggle('hidden', loadFailed || bgOnly);
  renderBgOnlyMetrics(bgOnly && !loadFailed ? summary : null);
  q('#matches-archetype-matrix')?.classList.toggle('hidden', bgOnly);
  renderMatchCharts(filtered, summary ?? undefined, { failed });
  // 留牌统计（F1-02）：只读服务端摘要（全量口径），摘要未到时整卡隐藏
  renderMulliganStats(summary ?? undefined);

  if (loading) {
    if (cap) {
      cap.classList.add('hidden');
      cap.textContent = '';
    }
    return null;
  }

  if (cap) {
    if (recs.length > st.matchesDisplayLimit || st.matchesCache.length < st.matchesTotal) {
      cap.classList.remove('hidden');
      // 截断提示数的是表格行（含战棋）：摘要的 total 只算非战棋，加回战棋局数（IR-H2-04）
      const capTotal = summary
        ? summary.total + summaryBgGames(summary)
        : Math.max(recs.length, st.matchesTotal);
      const capText = fmtPlural('matches.showingLatest', capTotal, {
        n: shown.length,
        total: capTotal,
      });
      cap.textContent =
        st.matchesCache.length < st.matchesTotal && !canLoadOlder
          ? `${capText} · ${fmt('matches.cacheFull', { n: MATCH_CACHE_MAX })}`
          : capText;
    } else {
      cap.classList.add('hidden');
      cap.textContent = '';
    }
  }
  return shown;
}

/** 已渲染的对局行（不含明细行）；局部追加时用来定位「从第几条接着画」 */
function renderedMatchRows(body: HTMLElement): HTMLTableRowElement[] {
  return [...body.querySelectorAll<HTMLTableRowElement>('tr.match-row')];
}

/** 一行对局的展开明细行：紧跟在它后面、同 data-match-key 的 `tr.match-detail-row` */
function detailRowOf(body: HTMLElement, recordKey: string): HTMLElement | null {
  return body.querySelector<HTMLElement>(
    `tr.match-detail-row[data-match-key="${CSS.escape(recordKey)}"]`,
  );
}

/**
 * 展开 / 折叠一行：只插拔它自己的明细行。
 *
 * 旧写法是改完展开集就 renderMatches() 整表重建——累计加载到 2000 级之后，点一下要
 * 重建上万个节点，滚动位置、焦点、笔记草稿全靠额外的保护逻辑兜。这里改为就地插拔，
 * 并把指纹补齐到「已渲染」的状态，免得下一次 renderMatches 把整表再画一遍。
 */
function toggleMatchExpand(m: MatchRecord, tr: HTMLTableRowElement): void {
  const body = q('#matches-body');
  if (!body) return;
  const recordKey = tr.dataset.matchKey ?? matchRecordKey(m);
  if (st.expandedMatchKeys.has(recordKey)) {
    st.expandedMatchKeys.delete(recordKey);
    if (st.matchReplayPlayKey === recordKey) stopMatchReplayPlay();
    // 折叠即删游标：不再累积进指纹序列化，方向键也不会驱动已折叠行（R-10）
    dropReplayCursor(st.matchReplayStep, recordKey);
    if (st.matchReplayFocus === recordKey) st.matchReplayFocus = '';
    detailRowOf(body, recordKey)?.remove();
    tr.classList.remove('expanded');
    tr.setAttribute('aria-expanded', 'false');
  } else {
    st.expandedMatchKeys.add(recordKey);
    tr.classList.add('expanded');
    tr.setAttribute('aria-expanded', 'true');
    tr.after(renderMatchDetailRow(m));
  }
  syncMatchesRenderedFp();
  host.reconcileMainCardPop();
}

/** 战棋英雄皮肤 → 基础英雄 id（去掉 `_SKIN_*` 后缀；与 Rust `hm_core::bg::hero_picks::bg_hero_base_id` 同口径） */
function bgHeroBaseId(cardId: string | undefined): string {
  if (!cardId) return '';
  const at = cardId.indexOf('_SKIN_');
  return at > 0 ? cardId.slice(0, at) : cardId;
}

/** 一行对局（不含明细行）。展开态由调用方保证与 st.expandedMatchKeys 一致 */
function buildMatchRow(m: MatchRecord): HTMLTableRowElement {
  const recordKey = matchRecordKey(m);
  const tr = document.createElement('tr');
  tr.className = 'match-row';
  tr.dataset.matchKey = recordKey;
  tr.tabIndex = 0;
  // 不挂 role=button（UI-17）：那会把整行从表格语义里摘掉，读屏读不到列头与单元格。
  // 行保持 row 语义，可展开性由 aria-expanded 表达（ARIA 1.2 的 row 支持该属性），
  // Enter / 空格由下面的 keydown 接管
  const expanded = st.expandedMatchKeys.has(recordKey);
  tr.setAttribute('aria-expanded', expanded ? 'true' : 'false');
  const hasNote = !!(m.note && m.note.trim()); // matchRowHasNote
  if (hasNote) tr.classList.add('has-note');
  if (expanded) tr.classList.add('expanded');

  const isBg = isBattlegroundsMatch(m);
  const oppText = isBg
    ? t('matches.bgLobby')
    : `${tEnum('class', m.oppClass)}${m.oppName ? ` (${m.oppName.split('#')[0]})` : ''}`;

  // IR-H2-04：战棋局没有职业，「我方」列写英雄名（旧实现 tEnum 缺职业 →「未知」）
  const mineText = isBg && m.bgHeroName ? m.bgHeroName : tEnum('class', m.myClass);
  // IR2-D-14：战棋局「我方」格悬停出英雄大图——与战棋英雄表同一出口（格上 data-card-id，#content 的
  // 悬停委托接管）。按基础英雄 id（去掉 `_SKIN_*` 后缀，口径同 Rust `bg_hero_base_id` / 摘要的英雄聚合）
  const heroCardId = isBg ? bgHeroBaseId(m.bgHeroCardId) : '';

  const cells: string[] = [
    fmtTime(m.ts),
    tEnum('gt', m.gameType),
    mineText,
    oppText,
    '', // 结果列单独填（形状 / 颜色 / 星）
    String(m.turns),
    m.durationSec ? fmtDuration(m.durationSec) : '—',
  ];
  cells.forEach((text, i) => {
    const td = document.createElement('td');
    if (i === 0) {
      // NEW-ui-css-02：时间与笔记标记放进一个弹性容器，时间收缩、标记不收缩——固定表格布局下时间列定宽，
      // 英文 12 小时制 10–12 月（「12/23, 09:05 PM」）加标记放不下时，单元格的省略号会先吞掉行尾的
      // 笔记图标（行级「有笔记」唯一标识）；现在放不下只截时间文字，标记恒在
      const cell = document.createElement('span');
      cell.className = 'match-time-cell';
      const span = document.createElement('span');
      span.className = 'match-time';
      span.textContent = text;
      cell.append(span);
      const mark = document.createElement('span');
      mark.className = 'match-note-mark';
      setTip(mark, t('matches.hasNote'));
      mark.append(icon('i-note', 'ic sm'));
      mark.style.display = hasNote ? '' : 'none';
      cell.append(mark);
      td.append(cell);
    } else if (i === 4) {
      fillResultCell(td, m, isBg);
    } else {
      td.textContent = text;
    }
    if (i === 3) setTip(td, text);
    if (i === 2 && heroCardId) {
      td.dataset.cardId = heroCardId;
    } else if (i === 1 || i === 2) {
      // IR2-E-24：固定表格布局下七格一律单行，放不下出省略号——模式 / 我方两格挂「截断才出」的 tip
      //（战棋英雄格不挂：悬停已出英雄大图，大图上有全名）
      setTip(td, text);
      td.setAttribute('data-tip-overflow', '');
    }
    tr.append(td);
  });

  tr.addEventListener('click', () => toggleMatchExpand(m, tr));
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
    toggleMatchExpand(m, tr);
  });
  return tr;
}

/** 把 recs[from..] 追加到表体（连同展开中的明细行） */
function appendMatchRows(body: HTMLElement, recs: MatchRecord[], from: number): void {
  for (const m of recs.slice(from)) {
    const tr = buildMatchRow(m);
    body.append(tr);
    if (st.expandedMatchKeys.has(tr.dataset.matchKey!)) body.append(renderMatchDetailRow(m));
  }
}

function renderMatchesContent(): void {
  if (!liveState()) return;
  const body = q('#matches-body');
  if (!body) return;
  const shown = renderMatchesChrome();
  body.innerHTML = '';
  if (!shown) {
    fillSkeletonRows(body, matchTableColCount());
    return;
  }
  appendMatchRows(body, shown, 0);
}

/**
 * 「加载更早」之后的增量渲染（U5）：新记录只会出现在列表末尾
 * （本地放宽上限是往后多显示几条；服务端翻页拿到的是更早的对局，reverse 之后同样在末尾），
 * 所以已经画好的行原样留着，只追加多出来的那一段。
 *
 * 表体为空（此前是空态 / 骨架）时退回整表重建：没有「已画好的部分」可续。
 */
function growMatchesRows(): void {
  if (!liveState()) return;
  const body = q('#matches-body');
  if (!body) return;
  const rendered = renderedMatchRows(body);
  if (!rendered.length) {
    renderMatches();
    return;
  }
  const shown = renderMatchesChrome();
  if (!shown) {
    renderMatches();
    return;
  }
  // 已画好的那一段必须与新列表的前缀逐键一致，否则不是「只追加」，老实重建
  const prefixIntact =
    shown.length >= rendered.length &&
    rendered.every((tr, i) => tr.dataset.matchKey === matchRecordKey(shown[i]!));
  if (!prefixIntact) {
    renderMatches();
    return;
  }
  appendMatchRows(body, shown, rendered.length);
  syncMatchesRenderedFp();
  host.reconcileMainCardPop();
}

function scheduleMatchesRetry(): void {
  if (st.matchesRetryTimer != null) return;
  const delay = st.matchesRetryDelayMs;
  st.matchesRetryTimer = window.setTimeout(() => {
    st.matchesRetryTimer = null;
    void maybeRefetchMatches(true);
  }, delay);
  st.matchesRetryDelayMs = Math.min(30_000, delay * 2);
}

/** 战绩页重新可见：不可见期间攒下的刷新补拉一次（IR2-H-05）。 */
export function refetchMatchesIfStale(): void {
  if (!st.matchesStale) return;
  void maybeRefetchMatches(true);
}

export async function maybeRefetchMatches(force = false): Promise<void> {
  const state = liveState();
  if (!state) return;
  const streamerMode = !!state.settings.streamerMode;
  const result = state.game.result ?? '';
  const enteredTerminal = !!result && result !== st.matchesLastResult;
  st.matchesLastResult = result;
  const modeChanged = st.matchesLastRequestedStreamerMode !== streamerMode;
  st.matchesLastRequestedStreamerMode = streamerMode;
  // 初始一次、主播模式切换一次、每局首次进入终局一次；清场/开局不再重复拉全量历史。
  if (!force && st.matchesLoaded && !modeChanged && !enteredTerminal) return;
  // IR2-H-05：战绩页不可见（别的页签 / 主窗最小化到托盘）时，版本号与终局刷新只标脏——每局结束
  // 整页 200 条完整记录（≈1.2 MB）+ 汇总 + 对阵矩阵 + 整表重建。首拉与隐私边界（主播模式切换）照常
  if (st.matchesLoaded && !modeChanged && !(host.matchesVisible?.() ?? true)) {
    st.matchesStale = true;
    return;
  }
  st.matchesStale = false;
  const reason = force
    ? `force:${state.matchesRevision}`
    : !st.matchesLoaded
      ? 'initial'
      : modeChanged
        ? 'privacy'
        : `result:${result}`;
  const filterKey = matchFilterKey();
  const key = `${reason}|${streamerMode ? 1 : 0}|${filterKey}`;
  if (key === st.matchesKey) return;
  // 筛选变更后 matchesLoaded=false，随后的普通 render 会以 reason=initial 再发一次同筛选的
  // 全量分页：同（主播模式|筛选键）在途时非 force 调用直接跳过（R-26）
  const flightKey = `${streamerMode ? 1 : 0}|${filterKey}`;
  if (!force && st.matchesInFlightKey === flightKey) return;
  st.matchesKey = key;
  const seq = ++st.matchesFetchSeq;
  st.matchesInFlightKey = flightKey;
  // 隐私边界优先：切入主播模式后，在脱敏 IPC 返回前绝不保留旧的真实 BattleTag DOM/缓存。
  if (streamerMode && st.matchesCacheStreamerMode !== true) {
    st.matchesCache = [];
    st.matchesRev++;
    renderMatches();
  }
  try {
    const page = await host.api.getMatchPage({
      offset: 0,
      limit: MATCH_PAGE_SIZE,
      ...matchFilterQuery(),
      includeArchived: includeArchivedSelected(),
    });
    if (
      seq !== st.matchesFetchSeq ||
      !!liveState()?.settings.streamerMode !== streamerMode ||
      filterKey !== matchFilterKey()
    ) {
      return;
    }
    // 同一范围内的版本号刷新：保住「加载更早」已翻出的记录与显示上限（D1-17）；
    // 只有筛选 / 主播模式变化、清除 / 归档（总数变少）才整页替换
    const merged =
      st.matchesLoaded && st.matchesCacheScope === flightKey
        ? mergeRefreshedMatchPage(
            st.matchesCache,
            st.matchesTotal,
            page.records,
            Number(page.total) || 0,
            MATCH_PAGE_SIZE,
            matchRecordKey,
          )
        : null;
    st.matchesCache = merged ?? page.records;
    st.matchesTotal = matchesTotalFromPage(page.total, st.matchesCache.length);
    // 勾了「含归档」时主进程不再回报 archived（范围内已含），保留上一次问到的局数
    if (page.archived !== undefined) st.matchesArchived = page.archived;
    st.matchesDisplayLimit = merged
      ? Math.max(st.matchesDisplayLimit, MATCH_PAGE_SIZE)
      : MATCH_PAGE_SIZE;
    st.matchesCacheScope = flightKey;
    st.matchesLoaded = true;
    st.matchesLoadError = false;
    st.matchesCacheStreamerMode = streamerMode;
    if (st.matchesRetryTimer != null) {
      window.clearTimeout(st.matchesRetryTimer);
      st.matchesRetryTimer = null;
    }
    st.matchesRetryDelayMs = 1000;
    st.matchesKey = '';
    st.matchesRev++;
    setMatchesLoading(false);
    renderMatches();
    void refreshMatchSummary();
    void refreshArchetypeMatrix();
    // 归档概览按战绩版本号去重：筛选变化引起的重拉不会再问一遍（IR2-D-05）
    void refreshArchiveSummary();
    host.renderDeckLibIfLoaded();
    host.syncActionButtons();
    // 卡组页对阵分布读战绩缓存：当前 tab 按指纹补渲染（R-15）
    host.scheduleRender();
  } catch {
    if (seq !== st.matchesFetchSeq) return;
    // 允许后续 state/render 重试；主播模式下继续保持空缓存，绝不回显未脱敏旧值。
    st.matchesKey = '';
    st.matchesLoaded = false;
    st.matchesLoadError = true;
    setMatchesLoading(false);
    if (streamerMode) {
      st.matchesCache = [];
      st.matchesCacheStreamerMode = true;
      st.matchesRev++;
    }
    renderMatches();
    scheduleMatchesRetry();
  } finally {
    if (seq === st.matchesFetchSeq) st.matchesInFlightKey = null;
  }
}

/** 战绩页：筛选 / 导出 / 分享图 / 加载更早（备份按 IR2-G-05 只留设置页） */
export function bindMatchesEvents(): void {
  const bumpMatchFilters = () => {
    stopMatchReplayPlay();
    cancelMatchSummaryRetry();
    st.matchesSummaryRetryDelayMs = 1000;
    invalidateMatchSummaryReq(st);
    st.matchesFetchSeq++;
    st.matchesKey = '';
    st.matchesLoaded = false;
    st.matchesCache = [];
    st.matchesTotal = 0;
    st.matchesSummaryKey = '';
    st.matchesDisplayLimit = MATCH_PAGE_SIZE;
    // 拉取在途：表格区骨架，不闪空态（§5.5）
    setMatchesLoading(true);
    renderMatches();
    // 分页与摘要并行；两者都有同键在途去重，不再多发一次全量请求（R-26）
    void maybeRefetchMatches(true);
    void refreshMatchSummary();
    void refreshArchetypeMatrix();
    host.syncActionButtons();
  };
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (btn.dataset.tab === 'matches') return;
      const key = st.matchReplayPlayKey;
      if (!key) return;
      stopMatchReplayPlay();
      applyMatchReplayDom(key);
    });
  });
  // 统计范围切换与筛选变更同路：清缓存、重拉分页与摘要（D4）
  q('#match-filter-archived')?.addEventListener('change', bumpMatchFilters);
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
    // 只在战绩页生效，且只驱动仍展开的步进行；未命中不 preventDefault（R-09）
    if (!document.querySelector('#tab-matches.active')) return;
    const target = e.target;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement
    ) {
      return;
    }
    const recordKey = replayArrowTarget(
      st.matchReplayFocus,
      st.matchReplayStep.keys(),
      st.expandedMatchKeys,
    );
    if (!recordKey) return;
    const cur = st.matchReplayStep.get(recordKey) ?? 0;
    setMatchReplayStep(recordKey, e.key === 'ArrowLeft' ? cur - 1 : cur + 1);
    e.preventDefault();
  });
  // 文本筛选框：input 去抖 280 ms，Enter 立即生效（对手名 / 笔记共用，R-21）
  const bindDebouncedFilter = (input: HTMLInputElement | null, delayMs = 280) => {
    if (!input) return;
    let timer: number | null = null;
    const fire = () => {
      timer = null;
      bumpMatchFilters();
    };
    input.addEventListener('input', () => {
      if (timer != null) window.clearTimeout(timer);
      timer = window.setTimeout(fire, delayMs);
    });
    input.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      if (timer != null) window.clearTimeout(timer);
      fire();
    });
  };
  bindDebouncedFilter(q<HTMLInputElement>('#match-filter-opp'));
  bindDebouncedFilter(q<HTMLInputElement>('#match-filter-note'));

  // 「更多筛选 · n」：切第二行显隐；标签里的 n 由 syncFilterMoreLabel 维护
  const moreBtn = q<HTMLButtonElement>('#btn-filter-more');
  moreBtn?.addEventListener('click', () => {
    const more = q('.filter-bar-more');
    if (!more) return;
    more.classList.toggle('hidden');
    syncFilterMoreLabel();
  });
  // 清除筛选：十个控件置空 + 重新拉取（页头 ghost 与空态里的那颗共用）
  const clearFilters = () => {
    if (!clearMatchFilterControls()) return;
    syncFilterMoreLabel();
    bumpMatchFilters();
  };
  q('#btn-filter-clear')?.addEventListener('click', clearFilters);
  q('#btn-matches-empty-clear')?.addEventListener('click', clearFilters);
  // 错误空态的「重试」（IR-E-14）与页顶错误横幅的「重试」（IR2-E-08）：立即重拉，不等退避定时器
  const retryNow = (): void => {
    setMatchesLoading(true);
    renderMatches();
    void maybeRefetchMatches(true);
  };
  q('#btn-matches-empty-retry')?.addEventListener('click', retryNow);
  q('#btn-matches-load-retry')?.addEventListener('click', retryNow);
  syncFilterMoreLabel();

  bindMatchesIoButtons();
  bindMatchesMoreButton();
  bindArchetypeMatrix();
}

hooks.renderMatches = renderMatches;
hooks.growMatches = growMatchesRows;
