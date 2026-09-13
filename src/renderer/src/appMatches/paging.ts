/**
 * 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。
 */
import { currentState as liveState } from '../shared/context.js';
import { onAsync } from '../shared/dom.js';
import { t } from '../shared/i18n.js';
import {
  MATCH_DISPLAY_STEP,
  MATCH_PAGE_SIZE,
  matchesCanLoadOlder,
  matchesTotalFromPage,
} from '../../../shared/matches.js';
import { toastErr, withButtonLoading } from '../ui/toast.js';
import { host, st, hooks } from './state.js';
import { matchRecordKey, filteredMatches, matchFilterQuery, matchFilterKey } from './filters.js';
import { setIoMsg } from './io.js';
import { q } from './ui.js';

/**
 * 「加载更早」分页：先放宽本地显示上限，再按筛选向后翻页拉取并合并去重。
 * 请求带游标 before = 本地缓存最旧一条的 recordKey（R-28）：主进程命中则严格取其之前的记录，
 * 两页之间新落库的对局不会让窗口错位；游标失效（已归档 / 已清空）时主进程回退到 offset 倒数，
 * 渲染层仍按键去重并做 total:0 兜底与缓存上限（D-10）。
 */
export function bindMatchesMoreButton(): void {
  onAsync(q('#btn-matches-more'), 'click', async () => {
    const button = q<HTMLButtonElement>('#btn-matches-more');
    if (!button || button.disabled) return;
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
    try {
      const oldest = st.matchesCache[0];
      // 按钮只进 loading 态（§4.3）：文字不变、宽度不跳
      const page = await withButtonLoading(button, () =>
        host.api.getMatchPage({
          offset: st.matchesCache.length,
          limit: MATCH_PAGE_SIZE,
          ...(oldest ? { before: matchRecordKey(oldest) } : {}),
          ...matchFilterQuery(),
        }),
      );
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
      // IPC 拒绝：toast + 行内双写，按钮保持可再点（R-07）
      toastErr(t('toast.loadMoreFailed'));
      setIoMsg('err', t('matches.loadOlderFailed'));
    }
  });
}
