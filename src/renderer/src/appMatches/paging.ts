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
import {
  matchRecordKey,
  filteredMatches,
  matchFilterQuery,
  matchFilterKey,
  includeArchivedSelected,
} from './filters.js';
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
      // 只是多显示几条本地已有的记录：追加即可，不必把上万个节点重建一遍（U5）
      hooks.growMatches();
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
          // 勾了「含归档」才把归档拼进同一条时间线，于是能一路翻进归档（D4）
          includeArchived: includeArchivedSelected(),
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
      if (page.archived !== undefined) st.matchesArchived = page.archived;
      st.matchesDisplayLimit += MATCH_DISPLAY_STEP;
      st.matchesRev++;
      // 服务端翻页拿到的都是更早的对局，reverse 之后落在列表末尾：同样只追加（U5）
      hooks.growMatches();
    } catch {
      // IPC 拒绝：toast + 行内双写，按钮保持可再点（R-07）
      toastErr(t('toast.loadMoreFailed'));
      setIoMsg('err', t('matches.loadOlderFailed'));
    }
  });
}
