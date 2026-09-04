/**
 * 主窗战绩页入口：初始化 / 整表重建 / 分页拉取 / 事件绑定。
 * 分节在 ./appMatches/：state（共享状态）、filters、charts、share、fingerprint、replay、detail、io、paging。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { preserveScrollTop } from './shared/dom.js';
import { tEnum, fmtTime, fmtDuration } from './shared/format.js';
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
  more.classList.toggle(
    'hidden',
    recs.length <= st.matchesDisplayLimit && st.matchesCache.length >= st.matchesTotal, // matchesMoreHidden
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

  const shown = recs.slice(0, st.matchesDisplayLimit);
  if (recs.length > st.matchesDisplayLimit || st.matchesCache.length < st.matchesTotal) {
    cap.classList.remove('hidden');
    cap.textContent = fmt('matches.showingLatest', {
      n: shown.length,
      total: summary?.total ?? Math.max(recs.length, st.matchesTotal),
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
  st.matchesKey = key;
  const seq = ++st.matchesFetchSeq;
  // 隐私边界优先：切入主播模式后，在脱敏 IPC 返回前绝不保留旧的真实 BattleTag DOM/缓存。
  if (streamerMode && st.matchesCacheStreamerMode !== true) {
    st.matchesCache = [];
    st.matchesRev++;
    renderMatches();
  }
  try {
    const page = await host.api.getMatchPage({
      offset: 0,
      limit: 200,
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
    st.matchesTotal = page.total || page.records.length;
    st.matchesDisplayLimit = 200;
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
    st.matchesDisplayLimit = 200;
    renderMatches();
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
    const target = e.target;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement
    ) {
      return;
    }
    const recordKey = st.matchReplayFocus || [...st.matchReplayStep.keys()].at(-1);
    if (!recordKey || !st.matchReplayStep.has(recordKey)) return;
    const cur = st.matchReplayStep.get(recordKey) ?? 0;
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

  bindMatchesIoButtons();
  bindMatchesMoreButton();
}

hooks.renderMatches = renderMatches;
