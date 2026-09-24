/**
 * 整表指纹：基线（lang/rev/筛选/展开集）+ 回放游标；回放局部更新后回写。
 */
import { currentState as liveState } from '../shared/context.js';
import { contentFpVolatile as contentFp } from '../shared/schedule.js';
import { host, st } from './state.js';
import { includeArchivedSelected, matchOppNameQuery } from './filters.js';
import { matchesLoading } from './ui.js';

/** 非回放的基线指纹输入：lang / rev / 筛选 / 展开集 / 表格加载态。回放游标单独拼接 */
export function matchesBaseFpInput(): unknown {
  return {
    lang: liveState()!.lang,
    rev: st.matchesRev,
    filters: [
      (host.$('#match-filter-mode') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-class') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-result') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-format') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-month') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-oppclass') as HTMLSelectElement | null)?.value ?? '',
      matchOppNameQuery(),
      (host.$('#match-filter-note') as HTMLInputElement | null)?.value.trim() ?? '',
      (host.$('#match-filter-coinplay') as HTMLSelectElement | null)?.value ?? '',
      (host.$('#match-filter-duration') as HTMLSelectElement | null)?.value ?? '',
    ],
    // 统计范围与归档局数（D4）：范围切换会换掉整份数据，归档局数写在筛选栏上
    scope: includeArchivedSelected(),
    archived: st.matchesArchived,
    expanded: [...st.expandedMatchKeys],
    // 加载态进指纹：筛选拉取在途 ↔ 回来之间 rev 可能不变（失败路径），
    // 不进指纹的话骨架会一直挂着（§5.5 `.is-loading`）。
    loading: matchesLoading(),
    // 拉取失败的空态（IR-E-14）：失败路径 rev 不变，不进指纹就一直停在「还没有对局记录」
    loadError: st.matchesLoadError,
    // 摘要失败（IR2-A-01）：同理，指标卡 / 图表要从「加载中」换成「统计暂不可用」
    summaryFailed: st.matchesSummaryFailedKey,
  };
}

/** 与 renderMatches 指纹同口径；局部位移后必须回写 lastMatchesFp，避免步进被当成整表 dirty */
export function matchesContentFp(): string {
  return contentFp({
    base: matchesBaseFpInput(),
    replay: [...st.matchReplayStep.entries()],
  });
}

/**
 * 回放局部更新后回写指纹。只有基线（非回放部分）与上次整表重建一致时才回写：
 * 若基线已变（例如笔记编辑中 renderMatches 故意提前返回、指纹未落盘的待渲染变更），
 * 回写会把这笔变更一并吸收、导致 blur 兜底重建被跳过 → 保持 lastMatchesFp 陈旧，
 * 让下一次 renderMatches 正常走整表重建。
 */
export function syncMatchesReplayFp(): void {
  if (!liveState()) return;
  if (contentFp(matchesBaseFpInput()) !== st.lastMatchesBaseFp) return;
  st.lastMatchesFp = matchesContentFp();
}

/**
 * 局部渲染（展开 / 折叠插拔明细行、加载更早只追加）之后把指纹补齐到「已渲染」的状态。
 *
 * 与 syncMatchesReplayFp 的区别：那条只在基线未变时回写，用来保证回放步进不吞掉待渲染的
 * 变更；这条是**基线本身刚被自己改掉**（展开集 / matchesRev）且 DOM 已同步跟上，两份指纹
 * 都要落到当前值，否则下一次 renderMatches 会把刚刚局部更新过的表再整体重画一遍。
 */
export function syncMatchesRenderedFp(): void {
  if (!liveState()) return;
  st.lastMatchesBaseFp = contentFp(matchesBaseFpInput());
  st.lastMatchesFp = matchesContentFp();
}
