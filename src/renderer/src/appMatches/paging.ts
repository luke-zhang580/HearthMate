/**
 * 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。
 */
import { currentState as liveState } from '../shared/context.js';
import { t } from '../shared/i18n.js';
import {
  MATCH_DISPLAY_STEP,
  MATCH_PAGE_SIZE,
  matchesCanLoadOlder,
  matchesTotalFromPage,
} from '../../../shared/matches.js';
import { host, st, hooks } from './state.js';
import { matchRecordKey, filteredMatches, matchFilterQuery, matchFilterKey } from './filters.js';

/**
 * 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。
 * 分页仍是「从尾部倒数」的 offset（主进程 stats.page；游标分页归 D 组跟进，R-28），
 * 渲染层只做 total:0 兜底与缓存上限（D-10）。
 */
export function bindMatchesMoreButton(): void {
  host.$('#btn-matches-more').addEventListener('click', async () => {
    const button = host.$('#btn-matches-more') as HTMLButtonElement;
    if (button.disabled) return;
    if (filteredMatches().length > st.matchesDisplayLimit) {
      st.matchesDisplayLimit += MATCH_DISPLAY_STEP;
      st.matchesRev++;
      hooks.renderMatches();
      return;
    }
    if (!matchesCanLoadOlder(st.matchesCache.length, st.matchesTotal)) return;
    const streamerMode = !!liveState()?.settings.streamerMode;
    const seq = st.matchesFetchSeq;
    const filterKey = matchFilterKey();
    const ioMsg = host.$('#matches-io-msg');
    button.disabled = true;
    try {
      const page = await host.api.getMatchPage({
        offset: st.matchesCache.length,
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
      const seen = new Set(st.matchesCache.map(matchRecordKey));
      const older = page.records.filter((record) => !seen.has(matchRecordKey(record)));
      st.matchesCache = [...older, ...st.matchesCache];
      // total:0 / 缺失时不得低于本地已知条数，否则「加载更早」永久隐藏（R-26）
      st.matchesTotal = matchesTotalFromPage(page.total, st.matchesCache.length);
      st.matchesDisplayLimit += MATCH_DISPLAY_STEP;
      st.matchesRev++;
      hooks.renderMatches();
    } catch {
      // IPC 拒绝：提示并保持按钮可再点（R-07）
      ioMsg.textContent = t('matches.loadOlderFailed');
      ioMsg.className = 'hint';
    } finally {
      button.disabled = false;
    }
  });
}
