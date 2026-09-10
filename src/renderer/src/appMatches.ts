/**
 * 主窗战绩页入口：初始化 / 整表重建 / 分页拉取 / 事件绑定。
 * 分节在 ./appMatches/：state（共享状态）、filters、charts、share、fingerprint、replay、detail、io、paging。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { preserveScrollTop } from './shared/dom.js';
import { tEnum, fmtTime, fmtDuration } from './shared/format.js';
import {
  MATCH_CACHE_MAX,
  MATCH_PAGE_SIZE,
  dropReplayCursor,
  matchesCanLoadOlder,
  matchesTotalFromPage,
  replayArrowTarget,
} from '../../shared/matches.js';
import { host, st, hooks, setHost, type AppMatchesHost } from './appMatches/state.js';
import {
  wlOf,
  matchRecordKey,
  filteredMatches,
  matchFilterQuery,
  matchFilterKey,
  cancelMatchSummaryRetry,
  refreshMatchSummary,
  refreshMatchFilters,
} from './appMatches/filters.js';
import { renderMatchCharts, isBattlegroundsMatch } from './appMatches/charts.js';
import { matchesBaseFpInput, matchesContentFp } from './appMatches/fingerprint.js';
import {
  stopMatchReplayPlay,
  applyMatchReplayDom,
  setMatchReplayStep,
} from './appMatches/replay.js';
import { renderMatchDetailRow } from './appMatches/detail.js';
import { bindMatchesIoButtons } from './appMatches/io.js';
import { bindMatchesMoreButton } from './appMatches/paging.js';

export type { AppMatchesHost } from './appMatches/state.js';
export { filteredMatches, wlOf } from './appMatches/filters.js';
export { renderBarStats } from './appMatches/charts.js';

export function initAppMatches(h: AppMatchesHost): void {
  setHost(h);
}

export function getMatchesRev(): number {
  return st.matchesRev;
}

export function getMatchesCache(): MatchRecord[] {
  return st.matchesCache;
}

export function getMatchesSummary(): MatchSummary | null {
  return st.matchesSummary;
}

/** 当前摘要对应的筛选键（卡组页对阵分布指纹用；R-15） */
export function getMatchesSummaryKey(): string {
  return st.matchesSummaryKey;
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
  const summary = st.matchesSummaryKey === matchFilterKey() ? st.matchesSummary : null;
  const hasRows = recs.length > 0;
  empty.style.display = hasRows ? 'none' : '';
  empty.textContent = st.matchesCache.length ? t('matches.emptyFiltered') : t('matches.empty'); // matchesEmptyKey
  table.style.display = hasRows ? '' : 'none';
  clickHint.style.display = hasRows ? '' : 'none';
  // 「加载更早」：本地还有未显示的，或服务端还有更早且缓存未达上限（D-10 渲染层上限）
  const canLoadOlder = matchesCanLoadOlder(st.matchesCache.length, st.matchesTotal);
  more.classList.toggle('hidden', recs.length <= st.matchesDisplayLimit && !canLoadOlder);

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

  const shown = recs.slice(0, st.matchesDisplayLimit);
  if (recs.length > st.matchesDisplayLimit || st.matchesCache.length < st.matchesTotal) {
    cap.classList.remove('hidden');
    const capText = fmt('matches.showingLatest', {
      n: shown.length,
      total: summary?.total ?? Math.max(recs.length, st.matchesTotal),
    });
    cap.textContent =
      st.matchesCache.length < st.matchesTotal && !canLoadOlder
        ? `${capText} · ${fmt('matches.cacheFull', { n: MATCH_CACHE_MAX })}`
        : capText;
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
    const expanded = st.expandedMatchKeys.has(recordKey);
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
      if (st.expandedMatchKeys.has(recordKey)) {
        st.expandedMatchKeys.delete(recordKey);
        if (st.matchReplayPlayKey === recordKey) stopMatchReplayPlay();
        // 折叠即删游标：不再累积进指纹序列化，方向键也不会驱动已折叠行（R-10）
        dropReplayCursor(st.matchReplayStep, recordKey);
        if (st.matchReplayFocus === recordKey) st.matchReplayFocus = '';
      } else {
        st.expandedMatchKeys.add(recordKey);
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

    if (st.expandedMatchKeys.has(recordKey)) {
      body.append(renderMatchDetailRow(m));
    }
  }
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
    });
    if (
      seq !== st.matchesFetchSeq ||
      !!liveState()?.settings.streamerMode !== streamerMode ||
      filterKey !== matchFilterKey()
    ) {
      return;
    }
    st.matchesCache = page.records;
    st.matchesTotal = matchesTotalFromPage(page.total, page.records.length);
    st.matchesDisplayLimit = MATCH_PAGE_SIZE;
    st.matchesLoaded = true;
    st.matchesCacheStreamerMode = streamerMode;
    if (st.matchesRetryTimer != null) {
      window.clearTimeout(st.matchesRetryTimer);
      st.matchesRetryTimer = null;
    }
    st.matchesRetryDelayMs = 1000;
    st.matchesKey = '';
    st.matchesRev++;
    renderMatches();
    void refreshMatchSummary();
    host.renderDeckLibIfLoaded();
    host.syncActionButtons();
    // 卡组页对阵分布读战绩缓存：当前 tab 按指纹补渲染（R-15）
    host.scheduleRender();
  } catch {
    if (seq !== st.matchesFetchSeq) return;
    // 允许后续 state/render 重试；主播模式下继续保持空缓存，绝不回显未脱敏旧值。
    st.matchesKey = '';
    st.matchesLoaded = false;
    if (streamerMode) {
      st.matchesCache = [];
      st.matchesCacheStreamerMode = true;
      st.matchesRev++;
      renderMatches();
    }
    scheduleMatchesRetry();
  } finally {
    if (seq === st.matchesFetchSeq) st.matchesInFlightKey = null;
  }
}

/** 战绩页：筛选 / 导出 / 备份 / 分享图 / 加载更早 */
export function bindMatchesEvents(): void {
  const bumpMatchFilters = () => {
    stopMatchReplayPlay();
    cancelMatchSummaryRetry();
    st.matchesSummaryRetryDelayMs = 1000;
    st.matchesSummarySeq++;
    st.matchesFetchSeq++;
    st.matchesKey = '';
    st.matchesLoaded = false;
    st.matchesCache = [];
    st.matchesTotal = 0;
    st.matchesSummaryKey = '';
    st.matchesDisplayLimit = MATCH_PAGE_SIZE;
    renderMatches();
    // 分页与摘要并行；两者都有同键在途去重，不再多发一次全量请求（R-26）
    void maybeRefetchMatches(true);
    void refreshMatchSummary();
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
  bindDebouncedFilter(host.$('#match-filter-opp') as HTMLInputElement | null);
  bindDebouncedFilter(host.$('#match-filter-note') as HTMLInputElement | null);

  bindMatchesIoButtons();
  bindMatchesMoreButton();
}

hooks.renderMatches = renderMatches;
