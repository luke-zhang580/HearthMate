/**
 * 战绩页分节模块共享的宿主与可变状态；分节只通过这里读写，入口经 hooks 提供 renderMatches。
 */
import { MATCH_PAGE_SIZE } from '../../../shared/matches.js';

export interface AppMatchesHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  syncActionButtons(): void;
  reconcileMainCardPop(): void;
  renderDeckLibIfLoaded(): void;
  /** 战绩缓存/摘要变化后让当前 tab 按指纹补渲染（卡组页对阵分布读战绩，R-15） */
  scheduleRender(): void;
  /**
   * 战绩页此刻是否可见（页签激活且主窗未隐藏，IR2-H-05）：不可见时版本号 / 终局刷新只标脏，
   * 切回再拉。缺省（单测宿主）按可见处理。
   */
  matchesVisible?(): boolean;
}

/** 注入的宿主（app.ts）；initAppMatches 时写入 */
export let host: AppMatchesHost;

export function setHost(h: AppMatchesHost): void {
  host = h;
}

/** 入口函数回调槽：分节模块需要触发重建时走这里，避免反向 import 入口 */
export const hooks = {
  renderMatches: (): void => {},
  /** 「加载更早」之后的增量渲染：只追加新出现在末尾的那一段（U5） */
  growMatches: (): void => {},
};

/** 战绩页共享可变状态（缓存/分页/摘要/回放游标） */
export const st = {
  lastMatchesFp: '',
  /** 上次整表重建时的非回放基线指纹：回放局部更新只允许在基线未变时回写 lastMatchesFp */
  lastMatchesBaseFp: '',
  matchesCache: [] as MatchRecord[],
  matchesTotal: 0,
  /** 已归档局数（D4）：未勾「含归档」时由 get-match-page 顺带回报，null = 尚未问到 */
  matchesArchived: null as number | null,
  matchesDisplayLimit: MATCH_PAGE_SIZE,
  matchesSummary: null as MatchSummary | null,
  matchesSummaryKey: '',
  matchesSummarySeq: 0,
  matchesSummaryRetryTimer: null as number | null,
  matchesSummaryRetryDelayMs: 1000,
  /** 摘要请求失败、退避重试中的筛选键（IR2-A-01）：与当前筛选键相同时界面写「统计暂不可用」；成功即清 */
  matchesSummaryFailedKey: '',
  matchesKey: '',
  matchesLoaded: false,
  matchesLastResult: '',
  matchesLastRequestedStreamerMode: null as boolean | null,
  matchesCacheStreamerMode: null as boolean | null,
  /** 当前缓存对应的（主播模式|筛选键）：版本号刷新时同一范围才合并保留更早页（D1-17） */
  matchesCacheScope: null as string | null,
  /** 战绩请求序号：主播模式切换或状态突发时丢弃乱序旧响应。 */
  matchesFetchSeq: 0,
  /** 在途分页请求键（主播模式|筛选键）：同键非 force 调用不再重复发 get-match-page（R-26） */
  matchesInFlightKey: null as string | null,
  /** 在途摘要请求的筛选键：同键调用去重（R-26） */
  matchesSummaryInFlightKey: null as string | null,
  matchesRetryTimer: null as number | null,
  matchesRetryDelayMs: 1000,
  /**
   * 首页拉取失败且手上没有任何记录（IR-E-14）：空态改显示「读取失败 · 正在自动重试」+「重试」，
   * 不再冒充「还没有对局记录」。拉取成功即清。
   */
  matchesLoadError: false,
  /** 战绩页不可见期间攒下的刷新（IR2-H-05）：切回战绩页 / 主窗重新可见时补拉一次 */
  matchesStale: false,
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
