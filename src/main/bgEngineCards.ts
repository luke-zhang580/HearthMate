/**
 * 官方引擎已实现卡表（`@firestone-hs/simulate-bgs-battle` 的 `cardMappings` 键集）
 * 在主进程的只读副本。
 *
 * 为什么不在主进程直接 require `cards/impl/_card-mappings.js`：该模块会拉起 700+ 个
 * 逐卡脚本实现，实测 +330 ms / +62 MB 常驻，足以打穿 80 ms 广播节流。卡表在 pro worker
 * 里本来就已加载，因此由 worker 在预热时把键集（约 1.3k 个短字符串）回传一次即可。
 *
 * 【fail-close 语义】键集未到达前 `bgEngineCardsKnown()` 为 false，调用方必须按
 * 「无法证明引擎支持」处理（隐藏概率），而不是按「引擎支持」放行——键集迟到只该让
 * 结果晚出现，绝不能让未建模的卡牌带出伪精确胜率。
 */

let engineCardIds: ReadonlySet<string> | null = null;

/** worker 预热回传（或单测注入）：null 表示重新回到「未知」态 */
export function setBgEngineCardIds(ids: readonly string[] | null): void {
  engineCardIds = ids && ids.length ? new Set(ids) : null;
}

/** 键集是否已就绪；false 时一切「引擎是否支持」的判断都必须 fail-close */
export function bgEngineCardsKnown(): boolean {
  return engineCardIds !== null;
}

/** 引擎是否实现了该卡；键集未就绪时恒为 false（见文件头 fail-close 语义） */
export function bgEngineKnowsCard(cardId: string): boolean {
  return !!cardId && !!engineCardIds?.has(cardId);
}

export interface BgTrinketRef {
  cardId: string;
  /** 归属玩家；仅用于诊断展示，不参与引擎输入 */
  playerId?: number;
}

export interface BgTrinketSupport<T extends BgTrinketRef> {
  /** 键集已就绪（false 时 unsupported 一律为空，由 known=false 驱动 fail-close） */
  known: boolean;
  supported: T[];
  /** 引擎无实现的饰品：整局 fail-close，并在 UI 列出是哪张 */
  unsupported: T[];
}

/**
 * 按引擎卡表给饰品分类。空列表恒返回 known=true：没有饰品就不存在「引擎是否支持」问题，
 * 不该因为键集未就绪而把无饰品的对局也拦下来。
 */
export function classifyBgTrinkets<T extends BgTrinketRef>(
  trinkets: readonly T[],
): BgTrinketSupport<T> {
  if (!trinkets.length) return { known: true, supported: [], unsupported: [] };
  if (!bgEngineCardsKnown()) return { known: false, supported: [], unsupported: [] };
  const supported: T[] = [];
  const unsupported: T[] = [];
  for (const t of trinkets) {
    if (bgEngineKnowsCard(t.cardId)) supported.push(t);
    else unsupported.push(t);
  }
  return { known: true, supported, unsupported };
}
