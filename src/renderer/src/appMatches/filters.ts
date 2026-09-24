/**
 * 筛选控件读取、筛选键、本地筛选与摘要（get-match-summary）拉取/退避重试；记录键与 W/L 口径助手。
 */
import { currentState as liveState } from '../shared/context.js';
import { t } from '../shared/i18n.js';
import { fillSelect } from '../shared/dom.js';
import { tEnum } from '../shared/format.js';
import {
  acceptMatchSummaryReq,
  beginMatchSummaryReq,
  facetOptions,
  matchDurationBucket,
  matchMonthKey,
  matchUiRecordKey,
  matchWlOf,
  matchOppNameHits,
  settleMatchSummaryReq,
} from '../../../shared/matches.js';
import { host, st, hooks } from './state.js';

/** 本页对已加载记录现算的 W/L；口径源是 Rust `hm_data::matches::record::match_wl_of`，TS 复刻由对拍向量锁住（C1-11） */
export const wlOf: (recs: readonly { result: string }[]) => {
  w: number;
  l: number;
  tied: number;
  decided: number;
  total: number;
  rate: number;
} = matchWlOf;

/** 口径单源：src/shared/matches.matchUiRecordKey（不是 stats.matchRecordKey） */
export const matchRecordKey: (record: MatchRecord) => string = matchUiRecordKey;

export function matchOppNameQuery(): string {
  return (host.$('#match-filter-opp') as HTMLInputElement | null)?.value.trim() ?? '';
}

/**
 * 统计范围（D4）：勾上「含归档」后分页 / 摘要 / CSV 三条路径一并把已归档历史拼进来。
 * 它不是第十一个筛选——不进 matchFilterQuery、不被「清除筛选」置空，但必须进 matchFilterKey，
 * 否则两种范围的分页与摘要会共用同一个去重键而互相串味。
 */
export function includeArchivedSelected(): boolean {
  return (host.$('#match-filter-archived') as HTMLInputElement | null)?.checked === true;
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
  return st.matchesCache.filter((m) => {
    if (mode && m.gameType !== mode) return false;
    if (klass && m.myClass !== klass) return false;
    if (result && m.result !== result) return false;
    if (format && m.formatType !== format) return false;
    if (month && monthKey(m.ts) !== month) return false;
    if (oppClass && m.oppClass !== oppClass) return false;
    if (noteQ && !(m.note ?? '').toLowerCase().includes(noteQ.toLowerCase())) return false;
    if (coinPlay && m.coinPlay !== coinPlay) return false;
    if (duration && matchDurationBucket(m.durationSec ?? 0) !== duration) return false;
    // 主播模式缓存已脱敏，对手名筛只信服务端 get-match-page
    if (!streamer && oppQ && !matchOppNameHits(m.oppName, oppQ)) return false;
    return true;
  });
}

export function matchFilterQuery(): {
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

/** 与 matchRecord.matchFilterKeyOf 同口径；末段是统计范围（D4），不属于筛选本身 */
export function matchFilterKey(): string {
  const query = matchFilterQuery();
  return `${query.gameType}\0${query.myClass}\0${query.result}\0${query.oppName}\0${query.formatType}\0${query.month}\0${query.oppClass}\0${query.note}\0${query.coinPlay}\0${query.duration}\0${includeArchivedSelected() ? 'all' : 'active'}`;
}

/**
 * 当前筛选键对应的摘要（IR2-A-01）：战绩页指标卡 / 图表 / 分享图的唯一数据源；
 * 筛选刚变、请求在途或失败退避中返回 null（界面走骨架，不在已加载页上现算）。
 */
export function readyMatchSummary(): MatchSummary | null {
  return st.matchesSummaryKey === matchFilterKey() ? st.matchesSummary : null;
}

/** 当前筛选键的摘要请求失败、正在退避重试（界面写「统计暂不可用」而不是「加载中」） */
export function matchSummaryFailed(): boolean {
  return st.matchesSummaryFailedKey !== '' && st.matchesSummaryFailedKey === matchFilterKey();
}

export function cancelMatchSummaryRetry(): void {
  if (st.matchesSummaryRetryTimer != null) {
    window.clearTimeout(st.matchesSummaryRetryTimer);
    st.matchesSummaryRetryTimer = null;
  }
}

function scheduleMatchSummaryRetry(key: string): void {
  if (st.matchesSummaryRetryTimer != null) return;
  const delay = st.matchesSummaryRetryDelayMs;
  st.matchesSummaryRetryTimer = window.setTimeout(() => {
    st.matchesSummaryRetryTimer = null;
    if (key === matchFilterKey()) void refreshMatchSummary();
  }, delay);
  st.matchesSummaryRetryDelayMs = Math.min(30_000, delay * 2);
}

export async function refreshMatchSummary(): Promise<void> {
  const key = matchFilterKey();
  // 同一筛选键已有在途请求：不重复发（分页成功回调与筛选变更都会调到这里，R-26）
  const seq = beginMatchSummaryReq(st, key);
  if (seq == null) return;
  try {
    const summary = await host.api.getMatchSummary({
      ...matchFilterQuery(),
      includeArchived: includeArchivedSelected(),
    });
    if (!acceptMatchSummaryReq(st, seq, key, matchFilterKey())) return;
    st.matchesSummary = summary;
    st.matchesSummaryKey = key;
    st.matchesSummaryFailedKey = '';
    cancelMatchSummaryRetry();
    st.matchesSummaryRetryDelayMs = 1000;
    st.matchesRev++;
    hooks.renderMatches();
    host.renderDeckLibIfLoaded();
    // 「分享」按钮只在摘要就绪后可用（IR2-A-01）：摘要一到就刷新按钮态
    host.syncActionButtons();
  } catch {
    if (acceptMatchSummaryReq(st, seq, key, matchFilterKey())) {
      // 保留上一份同键有效摘要，瞬时 IPC 失败按筛选键退避重试。
      scheduleMatchSummaryRetry(key);
      // 没有同键摘要时界面从「加载中」换成「统计暂不可用，正在重试」（IR2-A-01；失败键进指纹）
      if (st.matchesSummaryFailedKey !== key) {
        st.matchesSummaryFailedKey = key;
        hooks.renderMatches();
      }
    }
  } finally {
    settleMatchSummaryReq(st, seq);
  }
}

/**
 * 筛选下拉重建。摘要 IPC 失败时 facet 回退本地缓存，但缓存可能刚被 bumpMatchFilters 清空：
 * facetOptions 保证当前选中值始终在选项里，不会被 fillSelect 清掉并发出无筛选查询（R-05）。
 */
export function refreshMatchFilters(): void {
  const modeSel = host.$('#match-filter-mode') as HTMLSelectElement;
  const classSel = host.$('#match-filter-class') as HTMLSelectElement;
  const modes = facetOptions(
    st.matchesSummary?.facets.gameTypes,
    st.matchesCache.map((m) => m.gameType),
    modeSel.value,
  );
  const classes = facetOptions(
    st.matchesSummary?.facets.myClasses,
    st.matchesCache.map((m) => m.myClass),
    classSel.value,
  );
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
    const formats = facetOptions(
      st.matchesSummary?.facets.formatTypes,
      st.matchesCache.map((m) => (m.formatType === 'FT_UNKNOWN' ? undefined : m.formatType)),
      formatSel.value,
    );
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
    const months = facetOptions(
      st.matchesSummary?.facets.months,
      st.matchesCache.map((m) => monthKey(m.ts)),
      monthSel.value,
    );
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
    const oppClasses = facetOptions(
      st.matchesSummary?.facets.oppClasses,
      st.matchesCache.map((m) => m.oppClass),
      oppClassSel.value,
    );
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

/** 口径单源：src/shared/matches.matchMonthKey */
export const monthKey: (ts: number) => string = matchMonthKey;
