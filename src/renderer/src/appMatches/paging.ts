/**
 * 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。
 */
import { currentState as liveState } from '../shared/context.js';
import { host, st, hooks } from './state.js';
import { matchRecordKey, filteredMatches, matchFilterQuery, matchFilterKey } from './filters.js';
import { MATCH_DISPLAY_STEP, MATCH_PAGE_SIZE } from '../../../shared/matches.js';

/** 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。 */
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
    if (st.matchesCache.length >= st.matchesTotal) return;
    const streamerMode = !!liveState()?.settings.streamerMode;
    const seq = st.matchesFetchSeq;
    const filterKey = matchFilterKey();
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
      st.matchesTotal = page.total;
      st.matchesDisplayLimit += MATCH_DISPLAY_STEP;
      st.matchesRev++;
      hooks.renderMatches();
    } finally {
      button.disabled = false;
    }
  });
}
