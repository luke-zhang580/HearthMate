/**
 * overlay 计数徽章策略（无 DOM）。
 * renderer `overlay.ts` 必须与这里同口径。
 */

/** 结算/非对局不显示「本回合出牌」 */
export function playedThisTurnVisible(inGame: boolean, played: number): boolean {
  return inGame && played > 0;
}

/** 徽章数量或宿主高度变了才重测固定高度缩放；纯数字刷新（场攻）不重测 */
export function counterHostNeedsRefit(
  prev: { count: number; height: number },
  next: { count: number; height: number },
): boolean {
  return prev.count !== next.count || prev.height !== next.height;
}

/** 战棋玩家感知的酒馆轮数（TURN tag 双方各计一步，除 2 上取整） */
export function bgRound(turn: number): number {
  return Math.ceil(turn / 2);
}

/** overlay 费用曲线桶：0-1 / 2 / 3 / 4 / 5 / 6 / 7+（与卡组分析 0–7 八桶不同） */
export function costBucketIndex(cost: number): number {
  const c = Math.max(0, Math.floor(cost));
  if (c <= 1) return 0;
  if (c >= 7) return 6;
  return c - 1;
}

/** overlay 回合计时：m:ss（分钟不补零） */
export function formatMmSs(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${s.toString().padStart(2, '0')}`;
}

/** 战绩时长：mm:ss，分钟也补零，便于 tabular-nums 对齐 */
export function formatPaddedMmSs(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

/** overlay 页脚思考时间：开了计时、有对局或结算、且非「局外双 0」 */
export function thinkLineShouldShow(opts: {
  showTimer: boolean;
  inGame?: boolean;
  result?: string | null;
  myThinkSec?: number;
  oppThinkSec?: number;
}): boolean {
  if (!opts.showTimer) return false;
  if (!opts.inGame && !opts.result) return false;
  if ((opts.myThinkSec ?? 0) === 0 && (opts.oppThinkSec ?? 0) === 0 && !opts.inGame) return false;
  return true;
}

/** 固定高度面板 body zoom 夹在 0.7–2.2 */
export function clampBodyZoom(v: number): number {
  return Math.max(0.7, Math.min(v, 2.2));
}

/** state.lang → 卡图 CDN 路径段。缺省/非 en-US 用 zhCN（与 CardsDb.localeOf 的非中文→enUS 不同） */
export function overlayArtLocale(lang: string | undefined): string {
  return lang === 'en-US' ? 'enUS' : 'zhCN';
}

/** 品质标记：1/缺省 ★，2 ◆，3 ✦ */
export function qualityGlyph(premium: number): string {
  if (premium === 2) return '◆';
  if (premium === 3) return '✦';
  return '★';
}

/** 卡组名：有字用原名；竞技场无名字时用模式名；否则空兜底 */
export function overlayDeckDisplayName(
  name: string | undefined | null,
  arenaFallback: string | undefined,
  emptyFallback = '',
): string {
  const trimmed = (name ?? '').trim();
  if (trimmed) return trimmed;
  if (arenaFallback) return arenaFallback;
  return emptyFallback;
}

const GEN_POOL_HEADING_KEYS: Record<string, string> = {
  deck: 'pop.genPoolDeck',
  hand: 'pop.genPoolHand',
  died: 'pop.genPoolDied',
  oppDied: 'pop.genPoolOppDied',
  oppDeck: 'pop.genPoolOppDeck',
  oppClass: 'pop.genPoolOppClass',
  played: 'pop.genPoolPlayed',
  oppPlayed: 'pop.genPoolOppPlayed',
  discarded: 'pop.genPoolDiscarded',
};

export function genPoolHeadingKey(poolSource: string | undefined): string {
  return (poolSource && GEN_POOL_HEADING_KEYS[poolSource]) || 'pop.genPool';
}

const GEN_POOL_EMPTY_KEYS: Record<string, string> = {
  oppDeck: 'pop.genPoolNeedOppDeck',
  oppClass: 'pop.genPoolNeedOppClass',
  played: 'pop.genPoolPlayedEmpty',
  oppPlayed: 'pop.genPoolOppPlayedEmpty',
  discarded: 'pop.genPoolDiscardedEmpty',
};

export function genPoolEmptyKey(poolSource: string | undefined): string {
  return (poolSource && GEN_POOL_EMPTY_KEYS[poolSource]) || 'pop.genPoolEmpty';
}

/** 数值展示：整数原样，否则一位小数 */
export function overlayMetaNum(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 10) / 10);
}

const ORACLE_POP_DEFAULT = {
  title: 'pop.oracle',
  empty: 'pop.oracleEmpty',
  unknown: 'pop.oracleUnknown',
};

const ORACLE_POP_KEYS: Record<string, { title: string; empty: string; unknown: string }> = {
  mixtape: { title: 'pop.oracleMixtape', empty: 'pop.oracleMixtapeEmpty', unknown: 'pop.oracleMixtapeUnknown' },
  held3: { title: 'pop.oracleHeld', empty: 'pop.oracleHeldEmpty', unknown: 'pop.oracleIdUnknown' },
  fizzle: { title: 'pop.oracleFizzle', empty: 'pop.oracleFizzleEmpty', unknown: 'pop.oracleIdUnknown' },
  macaw: { title: 'pop.oracleMacaw', empty: 'pop.oracleMacawEmpty', unknown: 'pop.oracleIdUnknown' },
};

/** tess / 缺省走通用 Oracle 键；其余按 kind 分标题/空态/未知 */
export function oraclePopKeys(kind?: string): { title: string; empty: string; unknown: string } {
  return (kind && ORACLE_POP_KEYS[kind]) || ORACLE_POP_DEFAULT;
}
