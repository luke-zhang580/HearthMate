/**
 * 战绩页分节模块共享的宿主与可变状态；分节只通过这里读写，入口经 hooks 提供 renderMatches。
 */
export interface AppMatchesHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  syncActionButtons(): void;
  reconcileMainCardPop(): void;
  renderDeckLibIfLoaded(): void;
}

/** 注入的宿主（app.ts）；initAppMatches 时写入 */
export let host: AppMatchesHost;

export function setHost(h: AppMatchesHost): void {
  host = h;
}

/** 入口函数回调槽：分节模块需要触发整表重建时走这里，避免反向 import 入口 */
export const hooks = {
  renderMatches: (): void => {},
};

/** 战绩页共享可变状态（缓存/分页/摘要/回放游标） */
export const st = {
  lastMatchesFp: '',
  /** 上次整表重建时的非回放基线指纹：回放局部更新只允许在基线未变时回写 lastMatchesFp */
  lastMatchesBaseFp: '',
  matchesCache: [] as MatchRecord[],
  matchesTotal: 0,
  matchesDisplayLimit: 200,
  matchesSummary: null as MatchSummary | null,
  matchesSummaryKey: '',
  matchesSummarySeq: 0,
  matchesSummaryRetryTimer: null as number | null,
  matchesSummaryRetryDelayMs: 1000,
  matchesKey: '',
  matchesLoaded: false,
  matchesLastResult: '',
  matchesLastRequestedStreamerMode: null as boolean | null,
  matchesCacheStreamerMode: null as boolean | null,
  /** 战绩请求序号：主播模式切换或状态突发时丢弃乱序旧响应。 */
  matchesFetchSeq: 0,
  matchesRetryTimer: null as number | null,
  matchesRetryDelayMs: 1000,
  /** 战绩表展开中的稳定记录键（sourceKey；旧记录回退 ts）。 */
  expandedMatchKeys: new Set<string>(),
  /** 战绩缓存拉取版本号：整表 JSON 不进指纹，重新拉取处自增 */
  matchesRev: 0,
  /** 展开行的逐步回放游标；缺省 = 显示全部 */
  matchReplayStep: new Map<string, number>(),
  matchReplayPlayTimer: null as number | null,
  matchReplayPlayKey: '',
  matchReplayFocus: '',
};
