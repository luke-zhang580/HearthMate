/**
 * 悬浮层/主窗口共用的纯函数与常量（无 DOM、无 node/electron）。
 * 原 src/main/overlayCounters.ts：此前渲染层手工镜像这里的实现，现在两边都从本模块 import。
 */
import { stripSetPrefix } from './cardId.js';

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

/** 战绩时长：mm:ss，满小时 hh:mm:ss；分钟也补零，便于 tabular-nums 对齐 */
export function formatPaddedMmSs(sec: number): string {
  const n = Math.max(0, Math.floor(sec));
  const h = Math.floor(n / 3600);
  const m = Math.floor((n % 3600) / 60);
  const s = n % 60;
  if (h > 0) {
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }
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

/** 增量渲染指纹：可序列化则 JSON；失败由调用方给哨兵（overlay 用 fp:err，主窗可用 Date.now） */
export function contentFingerprint(slice: unknown): string | undefined {
  try {
    return JSON.stringify(slice);
  } catch {
    return undefined;
  }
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
  mixtape: {
    title: 'pop.oracleMixtape',
    empty: 'pop.oracleMixtapeEmpty',
    unknown: 'pop.oracleMixtapeUnknown',
  },
  held3: { title: 'pop.oracleHeld', empty: 'pop.oracleHeldEmpty', unknown: 'pop.oracleIdUnknown' },
  fizzle: {
    title: 'pop.oracleFizzle',
    empty: 'pop.oracleFizzleEmpty',
    unknown: 'pop.oracleIdUnknown',
  },
  macaw: {
    title: 'pop.oracleMacaw',
    empty: 'pop.oracleMacawEmpty',
    unknown: 'pop.oracleIdUnknown',
  },
};

/** tess / 缺省走通用 Oracle 键；其余按 kind 分标题/空态/未知 */
export function oraclePopKeys(kind?: string): { title: string; empty: string; unknown: string } {
  return (kind && ORACLE_POP_KEYS[kind]) || ORACLE_POP_DEFAULT;
}

export function bgHeroMine<T extends { isMine?: boolean }>(heroes: readonly T[]): T | undefined {
  return heroes.find((h) => h.isMine);
}

export function bgHeroOpp<T extends { isLastCombatOpponent?: boolean; isNextOpponent?: boolean }>(
  heroes: readonly T[],
): T | undefined {
  return heroes.find((h) => h.isLastCombatOpponent) ?? heroes.find((h) => h.isNextOpponent);
}

/** overlay VM：health 已是剩余生命；≤0 视为未见。与 tracker 读 tag 的 health−damage+armor 不同 */
export function bgHeroEffectiveHealth(
  h: { health: number; armor: number } | undefined,
): number | undefined {
  if (!h || h.health <= 0) return undefined;
  return h.health + h.armor;
}

export function bgTierFromHeroes(
  bg: {
    simTiers?: { mine: number; opp: number } | null;
    heroes: readonly {
      isMine?: boolean;
      isLastCombatOpponent?: boolean;
      isNextOpponent?: boolean;
      techLevel?: number;
    }[];
  },
  mine: boolean,
): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  const hero = mine ? bgHeroMine(bg.heroes) : bgHeroOpp(bg.heroes);
  return bgTechLevelOrDefault(hero?.techLevel);
}

function bgTechLevelOrDefault(techLevel?: number): number {
  return techLevel && techLevel > 0 ? techLevel : 1;
}

export function latestHeroBoard<T extends { turn: number }>(
  boards: readonly T[] | undefined,
): T | undefined {
  if (!boards?.length) return undefined;
  return [...boards].sort((a, b) => b.turn - a.turn)[0];
}

/** 场景 i18n：无 raw 用 misc.unknown；有 raw 用 scene.{raw}（缺键由 renderer 回退 scene.unknown） */
export function sceneI18nKey(raw?: string): string {
  return raw ? `scene.${raw}` : 'misc.unknown';
}

/** 随从池单档：31 进制滚动 hash，id 间用 0x7c 分隔 */
function bgPoolTierHash(cardIds: readonly string[]): number {
  let h = 0;
  for (const id of cardIds) {
    for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
    h = (h * 31 + 0x7c) >>> 0;
  }
  return h;
}

export function bgPoolSignature(
  tiers: readonly {
    tier: number;
    minions: readonly { cardId: string; remaining?: number; seen?: number }[];
  }[],
): string {
  let sig = '';
  for (const g of tiers) {
    const ids = g.minions.map((m) => m.cardId);
    const rem = g.minions.map((m) => `${m.seen ?? 0}:${m.remaining ?? ''}`).join(',');
    sig += `${g.tier}:${g.minions.length}:${bgPoolTierHash(ids).toString(36)}:${rem};`;
  }
  return sig;
}

/** 重摆：无 fail-close、非 Duo、双方有随从、且 IPC 在 */
export function bgResimAllowed(opts: {
  simUnsupportedReason?: string;
  hasDuoBoards?: boolean;
  mineLen: number;
  oppLen: number;
  apiPresent: boolean;
}): boolean {
  return (
    !opts.simUnsupportedReason &&
    !opts.hasDuoBoards &&
    opts.mineLen > 0 &&
    opts.oppLen > 0 &&
    opts.apiPresent
  );
}

/** overlay 重摆按钮：未折叠 + 双方有盘 + 可模拟（不含 apiPresent，那是实际发请求时） */
export function bgResimButtonVisible(opts: {
  collapsed: boolean;
  mineLen: number;
  oppLen: number;
  simUnsupportedReason?: string;
  hasDuoBoards?: boolean;
  showBgSim?: boolean;
}): boolean {
  return (
    !opts.collapsed &&
    opts.mineLen > 0 &&
    opts.oppLen > 0 &&
    !opts.simUnsupportedReason &&
    !opts.hasDuoBoards &&
    bgSimUiEnabled(opts.showBgSim)
  );
}

export function bgCombatAtkHp(atk?: number, health?: number): string {
  return atk != null && health != null ? `${atk}/${health}` : '';
}

export function bgCombatColHasTurn(turn?: number): boolean {
  return (turn ?? 0) > 0;
}

export function deckRunesVisible(
  runes?: { blood: number; frost: number; unholy: number } | null,
): boolean {
  return !!runes && (runes.blood > 0 || runes.frost > 0 || runes.unholy > 0);
}

/**
 * 独立面板窗口的合法 `?panel=` 取值（单源：与 main/overlayPolicy.EXTRA_PANELS 逐字对齐，
 * 由 rendererShared.test 的一致性断言锁死；渲染层不能 import main，故在 shared 留一份）。
 */
export const SOLO_PANEL_NAMES = ['deck', 'opp', 'bg', 'arena'] as const;
export type SoloPanelName = (typeof SOLO_PANEL_NAMES)[number];

/**
 * `?panel=` 是否为受支持的独立面板窗口（P1-2）。
 * 之前渲染层只认 deck/opp，bg/arena 窗口拿不到 body.solo-panel，
 * 于是既没有 -webkit-app-region:drag 的可拖标题栏，也没清掉圆角/边框/投影。
 */
export function isSoloPanelName(panel: string | null | undefined): panel is SoloPanelName {
  return !!panel && (SOLO_PANEL_NAMES as readonly string[]).includes(panel);
}

/* ---- 跟屏探测（主进程 mainWindows.syncOverlayToHearthstoneDisplay）的退避口径 ---- */

/** 跟屏探测连续失败时的退避上限（5 min）：失败常态化时不再每分钟起一次 PowerShell */
const OVERLAY_DISPLAY_PROBE_MAX_TTL_MS = 300_000;

/**
 * 下一次允许跟屏探测的最小间隔（P2-34）。
 *
 * 探测体是 `powershell -Command "... Add-Type -TypeDefinition $sig ..."`：每次都要
 * CodeDom → csc.exe 现场编译一段 C#。原实现只在**成功**解析出窗口中心后才落节流水位，
 * 两条失败路径（execFile error / 中心解析不出来）直接 return，于是 lastSyncAt 永远是 0、
 * overlayDisplaySyncDue 无条件放行，调用点每 8 s 一次就等于每 8 s 起一个 powershell.exe。
 *
 * 修好的口径是：水位记「尝试时刻」，并对连续失败做指数退避（baseTtl → 2× → 4× …，
 * 封顶 OVERLAY_DISPLAY_PROBE_MAX_TTL_MS），成功即复位到 baseTtl。
 */
export function overlayDisplayProbeTtlMs(
  failStreak: number,
  baseTtlMs: number,
  maxTtlMs = OVERLAY_DISPLAY_PROBE_MAX_TTL_MS,
): number {
  const base = Math.max(0, baseTtlMs);
  const n = Math.max(0, Math.floor(failStreak));
  if (n === 0) return base;
  // 指数增长前先夹一次幂次，避免 2**大数 变成 Infinity
  const factor = 2 ** Math.min(n, 20);
  return Math.min(Math.max(base, maxTtlMs === 0 ? 0 : base * factor), Math.max(base, maxTtlMs));
}

/** overlay 面板坐标：负值走默认，夹进视口并留 60px 边 */
export function clampOverlayPanelPos(
  pos: { x: number; y: number },
  defX: number,
  defY: number,
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: Math.max(0, Math.min(pos.x >= 0 ? pos.x : defX, innerW - margin)),
    y: Math.max(0, Math.min(pos.y >= 0 ? pos.y : defY, innerH - margin)),
  };
}

export function overlayPanelWidth(w: number, fallback = 280): number {
  return w > 0 ? w : fallback;
}

/** 固定高度：不低于 160，不超过视口剩余 / scale */
export function overlayPanelFixedHeight(
  requestedH: number,
  top: number,
  innerH: number,
  scale: number,
  minH = 160,
): number {
  const maxH = (innerH - top) / (scale || 1);
  return Math.max(minH, Math.min(requestedH, maxH));
}

export function overlayPanelZoomKey(opts: {
  explicitH: boolean;
  fontScale: number;
  overlayScale: number;
  width: string;
  height: string;
  innerW: number;
  innerH: number;
}): string {
  return `${opts.explicitH ? 1 : 0}|${opts.fontScale}|${opts.overlayScale}|${opts.width}|${opts.height}|${opts.innerW}x${opts.innerH}`;
}

/** 非对局且开预览、又没有真实奥秘时用演示数据 */
export function secretsUseDemo(
  inGame: boolean,
  overlayPreview: boolean,
  hasSecrets: boolean,
): boolean {
  return !inGame && overlayPreview && !hasSecrets;
}

/** 演示奥秘：镜像实体 / 寒冰护体 / 爆炸符文（已有 CORE 复刻，不新造 ID） */
export const DEMO_SECRET_IDS = ['CORE_EX1_294', 'CORE_EX1_289', 'CORE_LOOT_101'] as const;

/** locale 枚举键：`prefix.raw`；无 raw 由调用方自己回退 */
function i18nEnumKey(prefix: string, raw?: string): string | undefined {
  return raw ? `${prefix}.${raw}` : undefined;
}

export function i18nEnumValue(
  i18n: Record<string, string> | undefined,
  prefix: string,
  raw: string | undefined,
  emptyFallback: string,
): string {
  const key = i18nEnumKey(prefix, raw);
  if (!key || !raw) return emptyFallback;
  return i18n?.[key] ?? raw;
}

/** 主窗短时间：月/日 时:分（本地时区） */
export const FMT_TIME_OPTS: Intl.DateTimeFormatOptions = {
  month: 'numeric',
  day: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
};

/** 下个/最近对手最新 boards，否则任意有盘英雄，再退 lastBoard */
export function pickOppCombatBoard<
  TCard,
  THero extends {
    name: string;
    isNextOpponent?: boolean;
    isLastCombatOpponent?: boolean;
    boards?: { turn: number; cards: TCard[] }[];
    lastBoard?: TCard[];
  },
>(heroes: readonly THero[]): { turn: number; cards: TCard[]; label: string } | null {
  const next = heroes.find((h) => h.isNextOpponent);
  const lastCombat = heroes.find((h) => h.isLastCombatOpponent);
  const withBoards = heroes
    .filter((h) => h.boards && h.boards.length > 0)
    .map((h) => ({ hero: h, latest: latestHeroBoard(h.boards)! }))
    .sort((a, b) => b.latest.turn - a.latest.turn);
  const lastLatest = latestHeroBoard(lastCombat?.boards);
  const nextLatest = latestHeroBoard(next?.boards);
  const pick =
    (lastLatest && lastCombat ? { hero: lastCombat, latest: lastLatest } : null) ??
    (nextLatest && next ? { hero: next, latest: nextLatest } : null) ??
    withBoards[0] ??
    (next?.lastBoard?.length ? { hero: next, latest: { turn: 0, cards: next.lastBoard } } : null) ??
    (() => {
      const h = heroes.find((x) => x.lastBoard && x.lastBoard.length > 0);
      return h?.lastBoard ? { hero: h, latest: { turn: 0, cards: h.lastBoard } } : null;
    })();
  if (!pick) return null;
  return { turn: pick.latest.turn, cards: pick.latest.cards, label: pick.hero.name };
}

function bgCombatCardFields(c: {
  cardId: string;
  atk?: number;
  health?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  cleave?: boolean;
  megaWindfury?: boolean;
}): unknown[] {
  return [
    c.cardId,
    c.atk,
    c.health,
    c.taunt,
    c.divineShield,
    c.poisonous,
    c.venomous,
    c.windfury,
    c.reborn,
    c.cleave,
    c.megaWindfury,
  ];
}

type BgCombatCardLike = Parameters<typeof bgCombatCardFields>[0];

function bgCombatCardsSig(list: readonly BgCombatCardLike[] | undefined): unknown[][] {
  return (list ?? []).map((c) => bgCombatCardFields(c));
}

/** overlay 战斗快照指纹：我方盘 / 对手盘 / Duo 队友 / 英雄血甲等级 */
export function bgCombatSignature(opts: {
  mine?: { turn?: number; cards?: readonly BgCombatCardLike[] } | null;
  opp?: { turn?: number; label?: string; cards?: readonly BgCombatCardLike[] } | null;
  duo?: {
    myTeammate?: {
      playerId?: unknown;
      heroCardId?: unknown;
      board: { turn?: number; cards?: readonly BgCombatCardLike[] };
    } | null;
    oppTeammate?: {
      playerId?: unknown;
      heroCardId?: unknown;
      board: { turn?: number; cards?: readonly BgCombatCardLike[] };
    } | null;
  } | null;
  me?: { heroCardId?: string; health?: number; armor?: number; techLevel?: number };
  opponent?: { heroCardId?: string; health?: number; armor?: number; techLevel?: number };
  unsupported?: string;
  simContext?: unknown;
}): string {
  const cards = (list?: readonly BgCombatCardLike[]) => bgCombatCardsSig(list);
  return JSON.stringify({
    mine: [opts.mine?.turn, cards(opts.mine?.cards)],
    opp: [opts.opp?.label, opts.opp?.turn, cards(opts.opp?.cards)],
    duo: [
      opts.duo?.myTeammate?.playerId,
      opts.duo?.myTeammate?.heroCardId,
      opts.duo?.myTeammate?.board.turn,
      cards(opts.duo?.myTeammate?.board.cards),
      opts.duo?.oppTeammate?.playerId,
      opts.duo?.oppTeammate?.heroCardId,
      opts.duo?.oppTeammate?.board.turn,
      cards(opts.duo?.oppTeammate?.board.cards),
    ],
    heroes: [
      opts.me?.heroCardId,
      opts.me?.health,
      opts.me?.armor,
      opts.me?.techLevel,
      opts.opponent?.heroCardId,
      opts.opponent?.health,
      opts.opponent?.armor,
      opts.opponent?.techLevel,
    ],
    unsupported: opts.unsupported,
    simContext: opts.simContext,
  });
}

/** 卡牌弹窗坐标：overlay 优先左侧，主窗优先右侧；都夹进视口边距 8 */
export function cardPopPosition(opts: {
  prefer: 'left' | 'right';
  anchorLeft: number;
  anchorRight: number;
  anchorTop: number;
  popW: number;
  popH: number;
  innerW: number;
  innerH: number;
  gap?: number;
  margin?: number;
}): { x: number; y: number } {
  const gap = opts.gap ?? 10;
  const margin = opts.margin ?? 8;
  let x = opts.prefer === 'left' ? opts.anchorLeft - opts.popW - gap : opts.anchorRight + gap;
  if (opts.prefer === 'left') {
    if (x < margin) x = opts.anchorRight + gap;
    if (x + opts.popW > opts.innerW - margin)
      x = Math.max(margin, opts.innerW - opts.popW - margin);
  } else {
    if (x + opts.popW > opts.innerW - margin) x = opts.anchorLeft - opts.popW - gap;
    if (x < margin) x = Math.max(margin, opts.innerW - opts.popW - margin);
  }
  let y = opts.anchorTop;
  if (y + opts.popH > opts.innerH - margin) y = Math.max(margin, opts.innerH - opts.popH - margin);
  if (y < margin) y = margin;
  return { x, y };
}

/** 弹窗超高时按行估算：删 needRows 行后保留 keepItems 张 */
export function fitPopKeepItems(opts: {
  items: number;
  cols: number;
  overflow: number;
  rowH: number;
}): { needRows: number; keepItems: number } {
  const rows = Math.ceil(opts.items / opts.cols);
  const needRows = Math.min(rows, Math.ceil(opts.overflow / opts.rowH));
  const keepItems = Math.max(0, Math.min(opts.items, (rows - needRows) * opts.cols));
  return { needRows, keepItems };
}

/** 任一方已疲劳或牌库≤6 时显示疲劳徽章 */
export function fatigueAutoVisible(
  myFatigue: number,
  oppFatigue: number,
  deckLeft: number,
): boolean {
  return myFatigue > 0 || oppFatigue > 0 || deckLeft <= 6;
}

export function fatigueNextDamage(fatigue: number): number {
  return fatigue + 1;
}

/** 英雄技能次数：用过才自动显示 */
export function heroPowerAutoVisible(count: number): boolean {
  return count > 0;
}

/** 万灵节种族条：至少两种已打出随从种族才自动显示 */
export function menagerieAutoVisible(tribeCount: number): boolean {
  return tribeCount >= 2;
}

/** 本职业牌：非战棋且打出过才自动显示 */
export function classPlayedAutoVisible(count: number, bg: boolean): boolean {
  return !bg && count > 0;
}

/** 克苏恩 / 青玉那串：非战棋，有协同或已有数值才自动显示 */
export function cardSpecificCounterAuto(bg: boolean, value: number, synergy: boolean): boolean {
  return !bg && (value > 0 || synergy);
}

/** 深渊诅咒：只按该侧手牌伤害自动显示。邪教徒在我方、诅咒在对方手里，不能凭协同亮自己的 0。缺数隐藏。 */
export function abyssalAutoVisible(damage: number | undefined | null, bg: boolean): boolean {
  return !bg && damage != null && damage > 0;
}

const CTHUN_BASE_ATK = 6;
const CTHUN_BASE_HP = 6;

/** CTHUN_*_BUFF 是加成；本体 6/6（Firestone CthunParser：DEFAULT + tag） */
export function cthunBodyStats(atkBuff: number, hpBuff: number): { atk: number; hp: number } {
  return {
    atk: CTHUN_BASE_ATK + Math.max(0, atkBuff),
    hp: CTHUN_BASE_HP + Math.max(0, hpBuff),
  };
}

/** 下一个青玉体积：JADE_GOLEM 标签是已召唤次数，下一次 = tag+1 */
export function nextJadeSize(jadeTag: number): number {
  return Math.max(0, jadeTag) + 1;
}

/** 弹窗相关卡上限 / 生成池每页（overlay 与主窗同口径） */
export const POP_REL_MAX = 16;
export const GEN_PAGE = 16;
const POP_REL_TWO_COL_MIN = 8;

export function popRelTwoCol(count: number, threshold = POP_REL_TWO_COL_MIN): boolean {
  return count > threshold;
}

export function genPoolPageCount(shown: number, pageSize = GEN_PAGE): number {
  return Math.max(1, Math.ceil(shown / pageSize));
}

export function genPoolPageSlice<T>(shown: readonly T[], page: number, pageSize = GEN_PAGE): T[] {
  return shown.slice(page * pageSize, page * pageSize + pageSize);
}

/** i18n 缺键时回退原文（`t(key) === key`） */
export function i18nKeyOrRaw(translated: string, key: string, raw: string): string {
  return translated === key ? raw : translated;
}

/** 遮罩贴片：合法 0–1 比例用 pos，否则默认 */
export function maskTileRatio(
  pos: { x: number; y: number } | undefined,
  def: { x: number; y: number },
): { x: number; y: number } {
  const xr = pos && pos.x >= 0 && pos.x <= 1 ? pos.x : def.x;
  const yr = pos && pos.y >= 0 && pos.y <= 1 ? pos.y : def.y;
  return { x: xr, y: yr };
}

export function maskTilePixel(ratio: number, inner: number, margin: number): number {
  return Math.max(0, Math.min(Math.round(ratio * inner), inner - margin));
}

const HS_ART_TILE_BASE = 'https://art.hearthstonejson.com/v1/tiles/';

export function hsArtTileUrl(cardId: string): string {
  return `${HS_ART_TILE_BASE}${encodeURIComponent(cardId)}.png`;
}

/**
 * 背景图 CSS 值。双引号包裹：encodeURIComponent 不转义 `(` `)` `'` `!` `*`，
 * 裸 url(...) 里一个 `)` 就能截断声明（R-24；`"` 会被 encodeURIComponent 编成 %22，包裹安全）。
 */
export function hsArtTileCss(cardId: string): string {
  return `url("${hsArtTileUrl(cardId)}")`;
}

const HS_ART_RENDER_BASE = 'https://art.hearthstonejson.com/v1/render/latest/';

export function hsArtRenderUrl(locale: string, cardId: string, size = '256x'): string {
  return `${HS_ART_RENDER_BASE}${locale}/${size}/${encodeURIComponent(cardId)}.png`;
}

/** Firestone 整卡渲染 CDN（含 _golden / _diamond / _signature） */
const FIRESTONE_CARD_RENDER_BASE = 'https://static.firestoneapp.com/cards/';

export function firestonePremiumSuffix(premium: number): 'golden' | 'diamond' | 'signature' | null {
  if (premium === 1) return 'golden';
  if (premium === 2) return 'diamond';
  if (premium === 3) return 'signature';
  return null;
}

export function firestoneCardRenderUrl(
  locale: string,
  cardId: string,
  opts?: { size?: 256 | 512; premium?: number },
): string {
  const size = opts?.size ?? 512;
  const suf = opts?.premium != null ? firestonePremiumSuffix(opts.premium) : null;
  const file = suf
    ? `${encodeURIComponent(cardId)}_${suf}.png`
    : `${encodeURIComponent(cardId)}.png`;
  return `${FIRESTONE_CARD_RENDER_BASE}${locale}/${size}/${file}`;
}

export function handChipDerived(origin?: string, creatorCardId?: string): boolean {
  return origin === 'created' || !!creatorCardId;
}

export function handChipOriginClass(
  origin?: string,
): 'origin-created' | 'origin-start' | undefined {
  if (origin === 'created') return 'origin-created';
  if (origin === 'start') return 'origin-start';
  return undefined;
}

/**
 * 未知手牌圆球文案：对齐 Firestone turn-number。
 * 起手/调度为 M，其余为入手回合（非酒馆轮数）。
 */
export function handChipTurnLabel(turn: number, origin?: string): string {
  if (origin === 'start' || turn <= 0) return 'M';
  return String(turn);
}

/** HSJSON 圆形肖像（Firestone cardart 同用途） */
export function hsArtPortraitUrl(cardId: string): string {
  return `https://art.hearthstonejson.com/v1/256x/${encodeURIComponent(cardId)}.jpg`;
}

/**
 * Firestone opponent-card-infos 扇形偏移表（原始整数 × 0.2 → vh）。
 * 索引为手牌 ZONE_POSITION 顺序（0 起）；手牌数钳到 1–12。
 */
const HAND_ARC_LEFT_RAW: Record<number, readonly number[]> = {
  1: [-31],
  2: [-58, -4],
  3: [-75, -25, 23],
  4: [-95, -52, -7, 39],
  5: [-99, -65, -29, 6, 42],
  6: [-103, -75, -45, -15, 17, 45],
  7: [-106, -81, -56, -29, -3, 22, 46],
  8: [-104, -84, -62, -40, -17, 6, 28, 48],
  9: [-106, -87, -69, -49, -30, -10, 9, 29, 49],
  10: [-108, -90, -74, -56, -39, -21, -3, 15, 33, 50],
  11: [-109, -92, -76, -60, -44, -28, -13, 3, 20, 35, 50],
  12: [-109, -95, -80, -66, -51, -37, -22, -7, 9, 23, 38, 53],
};

const HAND_ARC_TOP_RAW: Record<number, readonly number[]> = {
  1: [29],
  2: [28, 29],
  3: [28, 28, 28],
  4: [14, 24, 29, 25],
  5: [15, 23, 30, 27, 21],
  6: [10, 21, 27, 31, 29, 23],
  7: [11, 21, 28, 31, 30, 26, 19],
  8: [9, 19, 25, 29, 31, 30, 26, 19],
  9: [3, 14, 23, 29, 31, 30, 28, 23, 15],
  10: [5, 14, 21, 26, 31, 32, 31, 29, 23, 16],
  11: [7, 15, 22, 28, 32, 34, 34, 32, 28, 23, 19],
  12: [3, 11, 18, 25, 29, 32, 33, 33, 31, 28, 23, 18],
};

const HAND_ARC_VH_SCALE = 0.2;

/** 竞技场三选一评分舞台的宽高比（Firestone 140vh × 100vh） */
const ARENA_DRAFT_STAGE_W_PER_H = 1.4;

/**
 * 竞技场三选一评分舞台几何（P2-30）。
 *
 * 原先纯 CSS：`width:140vh; max-width:100vw; left:50%; transform:translateX(-50%)`。
 * `max-width:100vw` 在视口宽高比 < 1.4 时把 140vh 夹成 100vw，
 * 而内部 13vh/55vh/80vh 三列区仍按未夹取的 140vh 坐标系算 → 评分块整体右移
 * (1.4H − W)/2。这里改由 JS 写死像素宽高，舞台永远是 1.4H × H，
 * 不再被视口宽度夹取；默认位置与原 `left:50%` 等价（可为负，即两侧溢出屏幕，
 * 由 body 的 overflow:hidden 裁掉，正是 Firestone 的原始口径）。
 */
export function arenaDraftStageRect(
  innerW: number,
  innerH: number,
): { width: number; height: number; defaultX: number; defaultY: number } {
  const h = Math.max(1, innerH);
  const w = Math.max(1, innerW);
  const width = Math.round(h * ARENA_DRAFT_STAGE_W_PER_H);
  return { width, height: h, defaultX: Math.round((w - width) / 2), defaultY: 0 };
}

/**
 * 评分舞台落位（P2-30）：坐标为 -1 的哨兵走 arenaDraftStageRect 的居中默认值
 * （可为负——舞台按设计溢出窗口两侧），用户拖过则夹进视口内至少留 60px 可抓。
 */
export function arenaDraftStagePos(
  pos: { x: number; y: number } | null | undefined,
  rect: { defaultX: number; defaultY: number },
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: pos && pos.x >= 0 ? Math.max(0, Math.min(pos.x, innerW - margin)) : rect.defaultX,
    y: pos && pos.y >= 0 ? Math.max(0, Math.min(pos.y, innerH - margin)) : rect.defaultY,
  };
}

/**
 * Firestone opponent-hand-widget：宽 = 游戏高（正方形条），高 = 0.1×游戏高，
 * 水平居中 left = 0.5×(W−H)。vh 偏移在此坐标系下才与原表对齐。
 */
export function handMarksArcSize(
  innerW: number,
  innerH: number,
): {
  width: number;
  height: number;
  defaultX: number;
  defaultY: number;
} {
  const h = Math.max(1, innerH);
  const w = Math.max(1, innerW);
  const width = Math.min(w, h);
  return {
    width,
    height: Math.round(h * 0.1),
    defaultX: Math.max(0, 0.5 * (w - h)),
    defaultY: 0,
  };
}

/**
 * 第 index 张手牌相对容器中线的 vh 偏移（Firestone 同口径）。
 * handSize>12 时按 12 张表比例映射。
 */
export function handArcOffsetVh(
  handSize: number,
  index: number,
): { leftVh: number; topVh: number } {
  if (handSize <= 0 || index < 0) return { leftVh: 0, topVh: 5.8 };
  const tableN = Math.max(1, Math.min(12, handSize));
  const leftTable = HAND_ARC_LEFT_RAW[tableN]!;
  const topTable = HAND_ARC_TOP_RAW[tableN]!;
  let i = index;
  if (handSize > 12) {
    i = Math.round((index / Math.max(1, handSize - 1)) * (tableN - 1));
  }
  i = Math.max(0, Math.min(leftTable.length - 1, i));
  const round1 = (n: number) => Math.round(n * 10) / 10;
  return {
    leftVh: round1(leftTable[i]! * HAND_ARC_VH_SCALE),
    topVh: round1(topTable[i]! * HAND_ARC_VH_SCALE),
  };
}

export function handMarksShouldShow(opts: {
  soloPanel: boolean;
  overlayEnabled: boolean;
  showOppHandMarks: boolean;
  inGame: boolean;
  handLen: number;
}): boolean {
  return (
    !opts.soloPanel &&
    opts.overlayEnabled &&
    opts.showOppHandMarks &&
    opts.inGame &&
    opts.handLen > 0
  );
}

export function curveBarHeightPct(count: number, max: number): number {
  return Math.round((count / Math.max(1, max)) * 100);
}

/** 卡组分析 8 桶标签：0–6 原样，7 为 7+ */
export function curveBarLabel(i: number): string {
  return i === 7 ? '7+' : String(i);
}

export function measureContentSpan(
  firstTop: number,
  lastTop: number,
  lastH: number,
  pad: number,
): number {
  return lastTop + lastH - firstTop + pad;
}

/** 调度助手：对局中且 turn≤1 */
function mulliganPhase(inGame: boolean, turn: number): boolean {
  return inGame && turn <= 1;
}

export function mulliganSectionVisible(inGame: boolean, turn: number, handLen: number): boolean {
  return mulliganPhase(inGame, turn) && handLen > 0;
}

/**
 * 调度留牌色阶：≥55 高 / ≤45 低 / 其余中。
 * 不是 arenaOfferWrTone（≥56 / ≥45）。
 */
export function mullKeepTone(keep: number): 'high' | 'mid' | 'low' {
  if (keep >= 55) return 'high';
  if (keep <= 45) return 'low';
  return 'mid';
}

/** 演示 / 跨原型聚合 / 未标可靠 / 无样本数 → 不当可信建议 */
export function mullKeepAdviceTrusted(opts: {
  sample: boolean;
  cloudAggregate: boolean;
  reliable?: boolean;
  n?: number;
}): boolean {
  return !opts.sample && !opts.cloudAggregate && opts.reliable === true && !!opts.n;
}

export function bgPanelShouldShow(hasBg: boolean, showBgPanel: boolean | undefined): boolean {
  return hasBg && showBgPanel !== false;
}

export function bgHeroHpText(health: number, armor: number): string {
  return armor > 0 ? `${health}+${armor}` : String(health);
}

/** 构筑英雄剩余生命：HEALTH − DAMAGE，不低于 0 */
function remainingHeroHp(health: number, damage: number): number {
  return Math.max(0, Math.floor(health) - Math.floor(damage));
}

export function constructedHeroVitals(
  v: { health?: number; damage?: number; armor?: number } | undefined,
): { hp: number; armor: number } | undefined {
  if (!v || v.health == null || !Number.isFinite(v.health)) return undefined;
  return {
    hp: remainingHeroHp(v.health, v.damage ?? 0),
    armor: Math.max(0, Math.floor(v.armor ?? 0)),
  };
}

/** 本局累计 + 本回合（有本回合才加括号） */
export function counterTurnSuffix(total: number, thisTurn: number): string {
  return thisTurn > 0 ? `${total} (${thisTurn})` : String(total);
}

export function bgTierStars(techLevel: number): string {
  return '⭐'.repeat(Math.max(1, Math.min(techLevel, 7)));
}

export function bgHeroPlacePrefix(place: number | undefined | null): string {
  return place != null ? `#${place} ` : '';
}

export function bgTrinketNames(trinkets: readonly { name: string }[] | undefined): string {
  return (trinkets ?? []).map((x) => x.name).join(' · ');
}

export function bgRecentBoards<T extends { turn: number }>(boards: readonly T[], n = 3): T[] {
  return [...boards].sort((a, b) => b.turn - a.turn).slice(0, n);
}

function playOrderIndexLabel(playIndex: number): string {
  return `#${playIndex}`;
}

export function boardAtkHp(atk: number | undefined, health: number | undefined): string {
  if (atk == null && health == null) return '';
  if (atk == null) return `?/${health}`;
  if (health == null) return `${atk}/?`;
  return `${atk}/${health}`;
}

export function playOrderRight(playIndex: number, atkHp: string): string {
  const idx = playOrderIndexLabel(playIndex);
  return atkHp ? `${atkHp} ${idx}` : idx;
}

type BoardKeywordMark =
  | 'taunt'
  | 'shield'
  | 'poison'
  | 'reborn'
  | 'windfury'
  | 'stealth'
  | 'frozen'
  | 'dormant'
  | 'lifesteal'
  | 'silence'
  | 'immune'
  | 'cantAttack';

/** 入场序行右侧可见关键词短标（完整列表仍可放 title） */
export function boardKeywordMarks(flags: {
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  reborn?: boolean;
  windfury?: boolean;
  stealth?: boolean;
  frozen?: boolean;
  dormant?: boolean;
  lifesteal?: boolean;
  silenced?: boolean;
  immune?: boolean;
  cantAttack?: boolean;
}): BoardKeywordMark[] {
  const out: BoardKeywordMark[] = [];
  if (flags.taunt) out.push('taunt');
  if (flags.divineShield) out.push('shield');
  if (flags.poisonous) out.push('poison');
  if (flags.reborn) out.push('reborn');
  if (flags.windfury) out.push('windfury');
  if (flags.stealth) out.push('stealth');
  if (flags.frozen) out.push('frozen');
  if (flags.dormant) out.push('dormant');
  if (flags.lifesteal) out.push('lifesteal');
  if (flags.silenced) out.push('silence');
  if (flags.immune) out.push('immune');
  if (flags.cantAttack) out.push('cantAttack');
  return out;
}

/** 关键词短标 → i18n 键（渲染层按此取文案，不再各自手拼 overlay.boardXxx） */
export const BOARD_MARK_I18N: Readonly<Record<BoardKeywordMark, string>> = {
  taunt: 'overlay.boardTaunt',
  shield: 'overlay.boardShield',
  poison: 'overlay.boardPoison',
  reborn: 'overlay.boardReborn',
  windfury: 'overlay.boardWindfury',
  stealth: 'overlay.boardStealth',
  frozen: 'overlay.boardFrozen',
  dormant: 'overlay.boardDormant',
  lifesteal: 'overlay.boardLifesteal',
  silence: 'overlay.boardSilence',
  immune: 'overlay.boardImmune',
  cantAttack: 'overlay.boardCantAttack',
};

export function manaCrystalLine(
  current: number | undefined,
  max: number | undefined,
): string | null {
  if (current == null && (max == null || max <= 0)) return null;
  if (current == null) return String(max);
  if (max == null || max <= 0) return String(current);
  return `${current}/${max}`;
}

/** 本回合剩余法力 = RESOURCES − RESOURCES_USED */
export function remainingMana(
  resources: number | undefined,
  used: number | undefined,
): number | undefined {
  if (resources == null || !Number.isFinite(resources)) return undefined;
  return Math.max(0, Math.floor(resources) - Math.max(0, Math.floor(used ?? 0)));
}

/** 武器攻/剩余耐久；缺一边则只出另一边 */
export function weaponAtkDurability(
  atk: number | undefined,
  durability: number | undefined,
  damage: number | undefined,
): string {
  const dur =
    durability == null
      ? undefined
      : Math.max(0, Math.floor(durability) - Math.max(0, Math.floor(damage ?? 0)));
  if (atk == null && dur == null) return '';
  if (atk == null) return String(dur);
  if (dur == null) return String(atk);
  return `${atk}/${dur}`;
}

export function collapseChevron(collapsed: boolean): '▸' | '▾' {
  return collapsed ? '▸' : '▾';
}

export function graveTotalCount(cards: readonly { count: number }[]): number {
  return cards.reduce((s, c) => s + c.count, 0);
}

export const GRAVE_POOL_KEYS = ['resurrect', 'deathrattle', 'murloc'] as const;

export function gravePoolBadgeVisible(count: number | undefined): boolean {
  return (count ?? 0) > 0;
}

export function timesCountLabel(count: number): string {
  return `×${count}`;
}

export function drawOddsColumnVisible(
  inGame: boolean,
  remaining: number,
  unreliable?: boolean,
): boolean {
  return inGame && remaining > 0 && !unreliable;
}

export function drawStatsVisible(
  inGame: boolean,
  remaining: number,
  unreliable?: boolean,
): boolean {
  return drawOddsColumnVisible(inGame, remaining, unreliable);
}

export function pendingOverflowShouldShow(inGame: boolean, overflow?: boolean): boolean {
  return inGame && !!overflow;
}

export function trinketsUnknownShouldShow(
  showBgSim: boolean | undefined,
  simResult: { trinketsUnknown?: boolean } | null | undefined,
): boolean {
  return showBgSim !== false && !!simResult?.trinketsUnknown;
}

export function statusProcessKind(running: boolean, detectError?: boolean): 'ok' | 'err' | '' {
  if (detectError && !running) return 'err';
  return running ? 'ok' : '';
}

export function cloudStatusDegraded(enabled: boolean, degraded?: boolean): boolean {
  return enabled && !!degraded;
}

/** 状态行时钟：优先数据源自报；缺省时用本地抓取时刻，避免成功后永远「拉取中」。 */
export function cloudStatusClock(sourceUpdatedAt?: number, fetchedAt?: number): number | undefined {
  if (sourceUpdatedAt != null && Number.isFinite(sourceUpdatedAt) && sourceUpdatedAt > 0) {
    return sourceUpdatedAt;
  }
  if (fetchedAt != null && Number.isFinite(fetchedAt) && fetchedAt > 0) {
    return fetchedAt;
  }
  return undefined;
}

const SIM_UNSUPPORTED_REASONS: ReadonlySet<string> = new Set([
  'duo',
  'trinket',
  'dark-gift',
  'anomaly',
  'mega-windfury',
]);

export function simUnsupportedI18nKey(reason: string | undefined): string {
  return reason && SIM_UNSUPPORTED_REASONS.has(reason)
    ? `bg.simUnsupported.${reason}`
    : 'bg.simUnsupported.unknown';
}

export function handChipSlotLabel(pos?: number): string | undefined {
  return pos != null && Number.isFinite(pos) && pos > 0 ? String(Math.floor(pos)) : undefined;
}

export function arenaOfferScoreLabel(rankScore?: number): string | undefined {
  return rankScore != null && Number.isFinite(rankScore) ? rankScore.toFixed(1) : undefined;
}

export function isArenaLiveGameType(gameType?: string): boolean {
  return gameType === 'GT_ARENA' || gameType === 'GT_UNDERGROUND_ARENA';
}

/**
 * 战棋名次分布柱的绘图轨道高度（px），与 main.css `.bg-place-wall{height:60px}` 配套：
 * 40 柱 + 2 间距 + 一行 11px/1.45 名次标签 ≈ 58。
 */
const BG_PLACE_WALL_TRACK_PX = 40;

/**
 * 名次分布柱高（P2-27）。原实现写的是百分比高度，而父列在 `align-items:flex-end`
 * 下高度是内容驱动的 auto，百分比对 auto 包含块退化为 auto，八根柱子一律塌成
 * min-height:2px、完全不传达信息。改成按轨道像素算，不依赖包含块高度解析。
 */
export function bgPlaceBarHeightPx(
  count: number,
  max: number,
  trackPx = BG_PLACE_WALL_TRACK_PX,
): number {
  const m = Math.max(1, max);
  const n = Math.max(0, count);
  return Math.max(2, Math.round((n / m) * Math.max(2, trackPx)));
}

export function drawBucketPct(sum: number, pool: number): number {
  return pool > 0 ? Math.round((sum / pool) * 100) : 0;
}

/**
 * 顶牌概率里「未知身份」补足档（P2-32）。
 *
 * 分母 deck.totalRemaining 取自日志牌库区实张数（含生成牌与未知牌），
 * 因此各费用段必须把 createdCards 一并计入，剩下的差额才是真正数不清身份的牌。
 * 七档 + 未知 = 100%，用户不会再看到「合计只有 50%」的费用段。
 */
export function drawBucketUnknownRemaining(
  totalRemaining: number,
  bucketSums: readonly number[],
): number {
  let known = 0;
  for (const n of bucketSums) known += n > 0 ? n : 0;
  return Math.max(0, Math.round(totalRemaining) - known);
}

/**
 * 竞技场协同提示的 i18n 键（P2-22）。
 *
 * arenaPickScore 往 synergies 里塞的是 `race.toUpperCase()`（MURLOC / DRAGON…）
 * 外加一个 'RELATED'；locales 只有 arena.synergy.RELATED 一个键，
 * 其余种族走现成的 race.* 字典，缺键时由 tOr 回退原 slug。
 */
export function arenaSynergyI18nKey(slug: string): string {
  return slug === 'RELATED' ? 'arena.synergy.RELATED' : `race.${slug}`;
}

/** 战棋随从根 id：剥 CORE_/VAN_ 与金色 `_G`，供商店对三连。 */
function bgBaseMinionId(cardId: string): string {
  return stripSetPrefix(cardId).replace(/_G$/i, '');
}

/** 商店这张是否补齐 triplesNear（场+手已有一对）。 */
export function bgShopCompletesTriple(
  shopCardId: string,
  near: readonly { cardId: string }[] | undefined,
): boolean {
  if (!shopCardId || !near?.length) return false;
  const want = bgBaseMinionId(shopCardId);
  if (!want) return false;
  return near.some((n) => n.cardId && bgBaseMinionId(n.cardId) === want);
}

export function bgEnvRowShouldShow(opts: {
  anomaly: boolean;
  trinkets: boolean;
  races: boolean;
  triples: boolean;
  gold?: boolean;
  curve?: boolean;
  shop?: boolean;
  mmr?: boolean;
}): boolean {
  return (
    opts.anomaly ||
    opts.trinkets ||
    opts.races ||
    opts.triples ||
    !!opts.gold ||
    !!opts.curve ||
    !!opts.shop ||
    !!opts.mmr
  );
}

export function bgPoolRenderKey(opts: {
  lang: string;
  collapsed: boolean;
  raceFilter: string;
  openTiers: readonly number[];
  poolFp: string;
}): string {
  return [
    opts.lang,
    opts.collapsed ? 1 : 0,
    opts.raceFilter,
    [...opts.openTiers].sort((a, b) => a - b).join(','),
    opts.poolFp,
  ].join('|');
}

/** 全屏 overlay 战棋对局：卡组面板无意义 */
export function deckPanelHiddenForBg(hasBg: boolean, soloPanel: boolean): boolean {
  return hasBg && !soloPanel;
}

/** 对手面板关着时，奥秘助手退到卡组面板 */
export function secretsFallbackToDeck(showSecrets: boolean, showOpponentPanel: boolean): boolean {
  return showSecrets && !showOpponentPanel;
}

export function turnLineMode(opts: {
  result?: string;
  inGame: boolean;
  turn: number;
}): 'result' | 'turn' | 'idle' {
  if (opts.result) return 'result';
  if (opts.inGame && opts.turn > 0) return 'turn';
  return 'idle';
}

export function turnElapsedShouldShow(
  showTimer: boolean,
  inGame: boolean,
  turnStartedAt?: number,
  matchStartedAt?: number,
): boolean {
  return showTimer && inGame && !!(turnStartedAt || matchStartedAt);
}

export function turnElapsedSec(now: number, startedAt: number): number {
  return (now - startedAt) / 1000;
}

export function bgLastCombatShouldShow(mine: unknown, opp: unknown): boolean {
  return !!mine || !!opp;
}

export function bgSimUiEnabled(showBgSim: boolean | undefined): boolean {
  return showBgSim !== false;
}

export function deckMetaInMatch(inGame: boolean, hasResult: boolean): boolean {
  return inGame || hasResult;
}

export function deckInitialTotal(cards: readonly { initial: number }[]): number {
  return cards.reduce((s, c) => s + c.initial, 0);
}

export function overlayFontPx(scale: number | undefined, base = 13): number {
  return Math.round(base * (scale ?? 1));
}

export function oppHandSectionVisible(
  showOppHand: boolean,
  handLen: number,
  mulliganCount: number,
): boolean {
  return showOppHand && (handLen > 0 || mulliganCount > 0);
}

export function oppCreatedHandCount(
  hand: readonly { origin?: string; creatorCardId?: string }[],
): number {
  return hand.filter((c) => handChipDerived(c.origin, c.creatorCardId)).length;
}

export type OppLinkCard = {
  origin?: string;
  cardId?: string;
  creatorCardId?: string;
  possibleCards?: readonly { cardId: string }[];
};

/** 对手生成/衍生物可能牌 → 我方剩余卡组联动键（CORE_/VAN_ 归一）。 */
export function oppCreatedLinkKeys(opp: {
  hand?: readonly OppLinkCard[];
  summoned?: readonly OppLinkCard[];
}): string[] {
  const keys = new Set<string>();
  const add = (id?: string) => {
    if (id) keys.add(stripSetPrefix(id));
  };
  const visit = (c: OppLinkCard, created: boolean) => {
    if (!created && !c.creatorCardId && !(c.possibleCards && c.possibleCards.length)) return;
    add(c.cardId);
    add(c.creatorCardId);
    for (const p of c.possibleCards ?? []) add(p.cardId);
  };
  for (const h of opp.hand ?? []) visit(h, h.origin === 'created');
  for (const s of opp.summoned ?? []) visit(s, true);
  return [...keys];
}

export function remainingDeckLinkKeys(
  cards: readonly { cardId: string; remaining: number }[] | undefined,
): string[] {
  const keys: string[] = [];
  const seen = new Set<string>();
  for (const c of cards ?? []) {
    if (c.remaining <= 0) continue;
    const k = stripSetPrefix(c.cardId);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    keys.push(k);
  }
  return keys;
}

export function cardLinkedToOpp(cardId: string, linkKeys: readonly string[]): boolean {
  const key = stripSetPrefix(cardId);
  return !!key && linkKeys.includes(key);
}

export function chipLinkedToDeck(card: OppLinkCard, deckKeys: readonly string[]): boolean {
  if (deckKeys.length === 0) return false;
  const set = new Set(deckKeys);
  const hits = [
    card.cardId,
    card.creatorCardId,
    ...(card.possibleCards ?? []).map((p) => p.cardId),
  ];
  return hits.some((id) => !!id && set.has(stripSetPrefix(id)));
}

/** 身份已知不在行上写「可能 N」。单源：src/shared/cardMarkers.showPossibleCount（T-11） */
export { showPossibleCount } from './cardMarkers.js';

export function oppDeckGuessVisible(
  showOppDeckGuess: boolean,
  deckImported: boolean,
  hasGuess = false,
): boolean {
  return showOppDeckGuess && (deckImported || hasGuess);
}

export function oppDeckDrawPct(remaining: number, deckCount: number, reliable: boolean): number {
  return reliable && deckCount > 0 && remaining > 0
    ? Math.min(100, Math.round((remaining / deckCount) * 100))
    : 0;
}

export function bgPoolRaces(
  tiers: readonly { minions: readonly { races: readonly string[] }[] }[],
): string[] {
  const raceSet = new Set<string>();
  for (const t of tiers) {
    for (const m of t.minions) for (const r of m.races) raceSet.add(r);
  }
  return [...raceSet].sort((a, b) => a.localeCompare(b));
}

export function bgPoolSelectedRace(filter: string | null | undefined): string | null {
  return filter && filter !== 'ALL' ? filter : null;
}

export function bgPoolFilterMinions<T extends { races: readonly string[] }>(
  minions: readonly T[],
  selected: string | null,
): T[] {
  return selected == null ? [...minions] : minions.filter((m) => m.races.includes(selected));
}

export function genPoolQueryMatch(name: string, cardId: string, query: string): boolean {
  const q = query.toLowerCase();
  return name.toLowerCase().includes(q) || cardId.toLowerCase().includes(q);
}

export function genPoolCostKey(cost: number): string {
  return String(Math.max(0, Math.floor(cost)));
}

export function genPoolStatMatch(value: number | undefined, selected: string): boolean {
  if (selected === '6+') return (value ?? -1) >= 6;
  return String(value ?? '') === selected;
}

export function genPoolPageClamp(page: number, shown: number, pageSize = GEN_PAGE): number {
  const pages = genPoolPageCount(shown, pageSize);
  if (page >= pages) return pages - 1;
  if (page < 0) return 0;
  return page;
}

export function dynamicEmptyOk(kind?: string, unknownCount?: number): boolean {
  return (
    kind === 'drawpool' ||
    kind === 'oracle' ||
    kind === 'genpool' ||
    !!(unknownCount && unknownCount > 0)
  );
}

export function relatedHiddenCount(
  total: number,
  shownParents: number,
  shownTokens: number,
): number {
  return total - shownParents - shownTokens;
}

export function appVersionLabel(raw: string): string {
  return `v${raw.replace(/^v/i, '')}`;
}

/** 回合提示音量：缺省 0.5，夹在 0.05–1 */
export function turnChimeVolume(raw: number | undefined): number {
  return Math.min(1, Math.max(0.05, raw ?? 0.5));
}

export function overlayResizeWidth(startW: number, dw: number, minW = 220, maxW = 420): number {
  return Math.max(minW, Math.min(startW + dw, maxW));
}

export function overlayDragPos(
  clientX: number,
  clientY: number,
  dx: number,
  dy: number,
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: Math.max(0, Math.min(clientX - dx, innerW - margin)),
    y: Math.max(0, Math.min(clientY - dy, innerH - margin)),
  };
}

export function bodyZoomFromMeasure(avail: number, natural: number): number {
  return clampBodyZoom(avail / natural);
}

export function bodyZoomNeedsFix(now: number, avail: number, slop = 2): boolean {
  return now > 0 && Math.abs(now - avail) > slop;
}

/**
 * 生成池浏览器是否渲染搜索框（P2-24）。
 *
 * 全屏悬浮层窗口建在 `focusable:false`（Windows WS_EX_NOACTIVATE）上，永远拿不到键盘焦点：
 * 输入框能点出光标却一个字符也收不到，按键全被送进炉石本体。
 * 独立面板窗口（?panel=…）没有该限制，照常给搜索框。费用/属性 chip 与翻页是纯点击，两处都保留。
 */
export function genPoolSearchEnabled(soloPanel: string | null | undefined): boolean {
  return !!soloPanel;
}

/** 可交互命中：面板内，或池浏览器挂在 #card-pop 上的控件；固定态提示条可点击关闭（O-10） */
export const OVERLAY_IGNORE_CLOSEST_SEL =
  '.panel, .arena-draft-handle, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip, .pop-pin-hint';

/* ---- 2026-09 扩充计数器的 Auto 口径（renderer overlayHud COUNTER_SPECS 同口径）---- */

/** 只有协同卡（卡组 / 对手已打出或导入）才自动显示（Firestone `cards` 门控） */
export function synergyOnlyAuto(bg: boolean, synergy: boolean): boolean {
  return !bg && synergy;
}

/** 元素连击：协同卡，或对手侧已连续 ≥2 回合（Firestone opponent 口径） */
export function elementalStreakAuto(
  side: 'mine' | 'opp',
  streak: number,
  synergy: boolean,
  bg: boolean,
): boolean {
  return !bg && (synergy || (side === 'opp' && streak >= 2));
}

const CEASELESS_BASE_COST = 100;

/** 无界空宇徽章：当前费用 (事件数) */
export function ceaselessLabel(events: number): string {
  const n = Math.max(0, Math.floor(events));
  return `${Math.max(0, CEASELESS_BASE_COST - n)} (${n})`;
}

const NAGA_GIANT_BASE_COST = 20;

/** 纳迦巨人当前费用 = max(0, 20 − 法术花费法力) */
export function nagaGiantCost(spellMana: number): number {
  return Math.max(0, NAGA_GIANT_BASE_COST - Math.max(0, Math.floor(spellMana)));
}

/** 过载徽章：欠费/锁定（锁定为 0 不显示） */
export function overloadLabel(owed: number, locked: number): string {
  return `${owed}${locked ? `/${locked}` : ''}`;
}

/* ---- 回合计时预算（renderer overlayMath 同口径） ---- */
/** 炉石单回合 75 秒；最后 20 秒拉绳。计时自日志读到 TURN 起算，与客户端有数秒偏差 */
export const TURN_BUDGET_SEC = 75;
export const TURN_ROPE_WARN_SEC = 20;
export type TurnTimerTone = 'ok' | 'warn' | 'rope';

export function turnTimerTone(elapsedSec: number): TurnTimerTone {
  if (elapsedSec >= TURN_BUDGET_SEC) return 'rope';
  if (elapsedSec >= TURN_BUDGET_SEC - TURN_ROPE_WARN_SEC) return 'warn';
  return 'ok';
}

/** 回合进度条百分比（0–100，超时封顶） */
export function turnProgressPct(elapsedSec: number): number {
  if (!Number.isFinite(elapsedSec) || elapsedSec <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((elapsedSec / TURN_BUDGET_SEC) * 100)));
}

/** 对手手牌 chip「在手已久」阈值（回合） */
const HAND_AGE_OLD_TURNS = 4;

export function handChipAgeOld(turnsInHand: number | undefined): boolean {
  return (turnsInHand ?? 0) >= HAND_AGE_OLD_TURNS;
}

/** 奥秘候选排序：可能的在前（保持池内原序），已排除沉底 */
export function sortSecretCandidates<T extends { possible: boolean }>(list: readonly T[]): T[] {
  const possible = list.filter((c) => c.possible);
  const excluded = list.filter((c) => !c.possible);
  return [...possible, ...excluded];
}

/** 奥秘助手标题计数：可能 x / 总 y */
export function secretPossibleCount(list: readonly { possible: boolean }[]): {
  possible: number;
  total: number;
} {
  return { possible: list.filter((c) => c.possible).length, total: list.length };
}

/** 手牌费用变化：负=减费，正=加费，0/缺省=无变化 */
export function handCostDelta(cost: number, baseCost: number | undefined): number {
  if (baseCost == null) return 0;
  return cost - baseCost;
}

/* ======================================================================
 * 悬浮层指纹切片与原位 patch 的纯逻辑（2026-09 审阅 O-01/O-04/O-06/O-07/O-20 等）。
 * 渲染层无测试框架：切片在这里定义成不依赖 window 的纯函数，
 * src/main/test/overlayFp.test.ts 做「改字段 → 指纹必变」表驱动锁定，
 * 渲染层只负责把 state 喂进来，不再各自手抄切片。
 * ====================================================================== */

/** 早退分支清空 DOM 后同步清指纹：返回被清的键（便于断言）。默认全清。 */
export function invalidateFps<T extends Record<string, string>>(
  store: T,
  keys: readonly (keyof T)[] = Object.keys(store) as (keyof T)[],
): (keyof T)[] {
  const cleared: (keyof T)[] = [];
  for (const k of keys) {
    if (!(k in store)) continue;
    (store as Record<keyof T, string>)[k] = '';
    cleared.push(k);
  }
  return cleared;
}

/** 战棋「上次战斗」区块本地状态（折叠 / 重摆 / 盘面 IO）——全部进主区指纹 */
interface BgCombatLocalState<Card, Odds> {
  bgCombatCollapsed: boolean;
  bgResimMode: boolean;
  bgResimMine: readonly Card[] | null;
  bgResimOpp: readonly Card[] | null;
  bgResimOdds: Odds | null;
  /** O-04：错误 / loading 态不进指纹时 resimError 永不显示、odds 已为 null 时 loading 也不显示 */
  bgResimStatus: 'idle' | 'loading' | 'error';
  bgBoardIoOpen: boolean;
  bgBoardIoText: string;
  bgBoardIoMsg: string;
}

/** O-04：战棋「上次战斗」本地状态 → 指纹切片（键序固定；每个字段都被 render 读到） */
export function bgCombatFpSlice<Card, Odds>(
  st: BgCombatLocalState<Card, Odds>,
): BgCombatLocalState<Card, Odds> {
  return {
    bgCombatCollapsed: st.bgCombatCollapsed,
    bgResimMode: st.bgResimMode,
    bgResimMine: st.bgResimMine,
    bgResimOpp: st.bgResimOpp,
    bgResimOdds: st.bgResimOdds,
    bgResimStatus: st.bgResimStatus,
    bgBoardIoOpen: st.bgBoardIoOpen,
    bgBoardIoText: st.bgBoardIoText,
    bgBoardIoMsg: st.bgBoardIoMsg,
  };
}

/** 战棋主区指纹输入（O-20：bgMmrSlice / bgTimeSlice 渲染进英雄场均 tooltip，必须进指纹） */
interface BgMainFpInput<Bg, Combat> {
  lang: string;
  bg: Bg;
  showBgPanel: boolean | undefined;
  showBgSim: boolean | undefined;
  bgMmrSlice: string | undefined;
  bgTimeSlice: string | undefined;
  combat: Combat;
}

export function bgMainFpSlice<Bg, Combat extends object>(
  input: BgMainFpInput<Bg, Combat>,
): Record<string, unknown> {
  return {
    lang: input.lang,
    bg: input.bg,
    showBgPanel: input.showBgPanel,
    showBgSim: input.showBgSim,
    bgMmrSlice: input.bgMmrSlice,
    bgTimeSlice: input.bgTimeSlice,
    ...input.combat,
  };
}

/** 对手面板指纹输入：settings 显隐开关 + 对手 VM + 面板读到的其它 state 片段 */
interface OppPanelFpInput<Opp extends OppFpVmLike, Secrets, Cloud> {
  lang: string;
  solo: string | null;
  opp: Opp;
  /** O-06：手牌 chip 的 linked 高亮依赖我方剩余牌库联动键，抽走联动牌时必须重建 */
  deckLinkKeys: readonly string[];
  inGame: boolean;
  gameType: string | undefined;
  secrets: Secrets | null;
  secretsKnown: unknown;
  preview: boolean;
  effects: unknown;
  gameChangers: unknown;
  board: unknown;
  grave: unknown;
  settings: {
    showOpponentPanel: boolean;
    showSecrets: boolean;
    showEffects: boolean;
    showPlayOrder: boolean;
    showOppHand: boolean;
    showOppDeckGuess: boolean;
    showGrave: boolean;
    showCounters: boolean;
  };
  graveCollapsed: boolean;
  overlayFold: Record<string, boolean>;
  archStat: unknown;
  cloudConstructed: Cloud | null;
}

interface OppFpVmLike {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: unknown;
  summoned: unknown;
  hand?: unknown;
  mulliganCount: number;
  deck: unknown;
  deckImported?: boolean;
  deckModelReliable?: boolean;
  holdModelReliable?: boolean;
  holdUnknownHand?: number;
  holdPool?: number;
  archetype?: unknown;
  guess?: unknown;
  history?: unknown;
}

export function oppPanelFpSlice<Opp extends OppFpVmLike, Secrets, Cloud>(
  input: OppPanelFpInput<Opp, Secrets, Cloud>,
): Record<string, unknown> {
  const st = input.settings;
  const opp = input.opp;
  return {
    lang: input.lang,
    solo: input.solo,
    opp: {
      klass: opp.klass,
      name: opp.name,
      handSize: opp.handSize,
      deckCount: opp.deckCount,
      played: opp.played,
      summoned: opp.summoned,
      hand: st.showOppHand ? opp.hand : null,
      mulliganCount: opp.mulliganCount,
      deck: st.showOppDeckGuess ? opp.deck : null,
      deckImported: opp.deckImported,
      deckModelReliable: opp.deckModelReliable,
      holdModelReliable: opp.holdModelReliable,
      holdUnknownHand: opp.holdUnknownHand,
      holdPool: opp.holdPool,
      archetype: opp.archetype,
      guess: st.showOppDeckGuess ? opp.guess : null,
      history: opp.history,
    },
    // 手牌 chip 只在 showOppHand 时构建；联动键只在那时影响 DOM
    deckLink: st.showOppHand ? input.deckLinkKeys : null,
    inGame: input.inGame,
    gameType: input.gameType,
    secrets: st.showSecrets ? input.secrets : null,
    secretsKnown: st.showSecrets ? input.secretsKnown : null,
    preview: input.preview,
    effects: st.showEffects ? input.effects : null,
    gameChangers: st.showEffects ? input.gameChangers : null,
    board: st.showPlayOrder ? input.board : null,
    grave: st.showGrave ? input.grave : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppHand: st.showOppHand,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    graveCollapsed: input.graveCollapsed,
    overlayFold: { ...input.overlayFold },
    archStat: input.archStat ?? null,
    cloudConstructed: input.cloudConstructed ?? null,
  };
}

/** 对手手牌弧形标记条指纹输入 */
interface HandMarksFpInput<Hand> {
  lang: string;
  hand: Hand;
  inGame: boolean;
  overlayEnabled: boolean;
  showOppHandMarks: boolean;
  /** chip linked 高亮依赖我方剩余牌库联动键 */
  deckLinkKeys: readonly string[];
}

export function handMarksFpSlice<Hand>(input: HandMarksFpInput<Hand>): Record<string, unknown> {
  return {
    lang: input.lang,
    hand: input.hand,
    inGame: input.inGame,
    overlayEnabled: input.overlayEnabled,
    showOppHandMarks: input.showOppHandMarks,
    deckLink: input.deckLinkKeys,
    arc: 1,
  };
}

/** 计数徽章一帧的可见集合（id 序即 DOM 序） */
export interface CounterBadgeItem {
  id: string;
  value: string;
}

type CountersPatchPlan = 'none' | 'values' | 'rebuild';

/**
 * O-07：计数徽章 patch 决策——
 * - id 序列与数值全同：什么都不做（不清 DOM、不读布局，tooltip 不被打断）；
 * - id 序列同、只有数值变：原位改 .counter-val；
 * - id 序列变（含首帧）：整建。
 */
export function countersPatchPlan(
  prev: readonly CounterBadgeItem[] | null,
  next: readonly CounterBadgeItem[],
): CountersPatchPlan {
  if (!prev) return next.length === 0 ? 'none' : 'rebuild';
  if (prev.length !== next.length) return 'rebuild';
  let valuesChanged = false;
  for (let i = 0; i < next.length; i++) {
    const a = prev[i]!;
    const b = next[i]!;
    if (a.id !== b.id) return 'rebuild';
    if (a.value !== b.value) valuesChanged = true;
  }
  return valuesChanged ? 'values' : 'none';
}

/** 计数徽章 title（悬停解释）：与 counterBadge 整建路径同口径，原位 patch 也用它 */
export function counterBadgeTitle(label: string, value: string, tip: string): string {
  return tip ? `${label} · ${value}\n${tip}` : `${label} · ${value}`;
}

/**
 * O-16：回合秒表下一跳的延时——对齐到 startedAt 的整秒边界（而非 setInterval 漂移），
 * 显示秒数恰在跨秒瞬间翻转，不跳秒不停两拍。无起点则按墙钟整秒。
 */
export function turnTickDelayMs(now: number, startedAt?: number | null): number {
  const base = startedAt && startedAt > 0 ? startedAt : 0;
  const phase = ((now - base) % 1000) + (now - base < 0 ? 1000 : 0);
  const delay = 1000 - phase;
  return delay <= 0 || delay > 1000 ? 1000 : delay;
}

/** O-16：秒表定时器是否该活着（局外 / 不显示计时 / 无起点都停） */
export function turnTimerShouldRun(opts: {
  inGame: boolean;
  showTimer: boolean;
  turnStartedAt?: number | null;
  matchStartedAt?: number | null;
}): boolean {
  if (!opts.inGame || !opts.showTimer) return false;
  return !!(opts.turnStartedAt || opts.matchStartedAt);
}

/** O-08：进度条改 transform: scaleX，填充比例 0–1（pct 0–100） */
export function turnProgressScale(pct: number): number {
  const p = Number.isFinite(pct) ? pct : 0;
  return Math.max(0, Math.min(1, p / 100));
}

/** O-15：「还有 N 张」累计——二次裁剪时不得用小数覆盖 */
export function fitMoreTotal(prevShown: number | undefined | null, trimmedNow: number): number {
  const prev = typeof prevShown === 'number' && Number.isFinite(prevShown) ? prevShown : 0;
  return Math.max(0, prev) + Math.max(0, trimmedNow);
}

/**
 * O-15：生成池仍超高时一次算出卡图 max-height（vh）：按超出像素直接减，
 * 6vh 步进向下取整，下限 16vh；不再在 while 里逐步减并反复读 offsetHeight。
 */
export function popArtMaxHeightVh(opts: {
  overPx: number;
  artPx: number;
  innerH: number;
  startVh?: number;
  minVh?: number;
  step?: number;
}): number {
  const start = opts.startVh ?? 52;
  const min = opts.minVh ?? 16;
  const step = opts.step ?? 6;
  if (opts.overPx <= 0 || opts.innerH <= 0 || opts.artPx <= 0) return start;
  const targetPx = opts.artPx - opts.overPx;
  const rawVh = (targetPx / opts.innerH) * 100;
  const stepped = Math.floor(rawVh / step) * step;
  return Math.max(min, Math.min(start, stepped));
}

/**
 * O-15：估算误差校正轮——按一次测量的超出像素与行高算出还要删的行数（≤ maxRows），
 * 不在 while 里每删一行读一次 offsetHeight。
 */
export function fitPopExtraRows(overPx: number, rowH: number, maxRows = 8): number {
  if (overPx <= 0 || rowH <= 0) return 0;
  return Math.max(0, Math.min(maxRows, Math.ceil(overPx / rowH)));
}

/**
 * O-13 / O-21：悬停协同高亮键集合（CORE_/VAN_ 归一）。
 * 渲染层只缓存这个 Set，不再长期持有整份 CardDetailVM；DOM 重建后按 Set 重涂。
 */
export function synergyKeySet(
  cardId: string,
  det: {
    related: readonly { cardId: string }[];
    parents: readonly { cardId: string }[];
    dynamic?: { cards?: readonly { cardId: string }[] } | null;
  },
  possibleIds: string,
): Set<string> {
  const ids = new Set<string>([stripSetPrefix(cardId)]);
  for (const c of det.related) ids.add(stripSetPrefix(c.cardId));
  for (const c of det.parents) ids.add(stripSetPrefix(c.cardId));
  for (const c of det.dynamic?.cards ?? []) ids.add(stripSetPrefix(c.cardId));
  for (const id of possibleIds.split(',')) {
    if (id) ids.add(stripSetPrefix(id));
  }
  return ids;
}

/** 某个 [data-card-id] 元素是否应带 .synergy（与 applyDeckSynergy 同口径） */
export function synergyLinked(opts: {
  elCardId: string | undefined;
  elPossibleIds: string | undefined;
  hoverKey: string;
  keys: ReadonlySet<string>;
  includeSelf: boolean;
}): boolean {
  if (!opts.elCardId) return false;
  const selfKey = stripSetPrefix(opts.elCardId);
  const selfOk = opts.includeSelf || selfKey !== opts.hoverKey;
  if (opts.keys.has(selfKey) && selfOk) return true;
  const poolKeys = (opts.elPossibleIds ?? '').split(',').filter(Boolean);
  return poolKeys.some((k) => stripSetPrefix(k) === opts.hoverKey);
}

/**
 * O-22：穿透状态去重——clickThroughLocked 翻转时上次已发值失效，必须重发；
 * 否则只在最终值变化时发。返回下一份记忆与是否发送。
 */
export interface IgnoreSendMemo {
  lastSent: boolean | null;
  lastLocked: boolean | null;
}

export function nextIgnoreSend(
  memo: IgnoreSendMemo,
  locked: boolean,
  ignore: boolean,
): { send: boolean; value: boolean; memo: IgnoreSendMemo } {
  const value = locked ? true : ignore;
  const lockFlipped = memo.lastLocked !== null && memo.lastLocked !== locked;
  const send = lockFlipped || memo.lastSent !== value;
  return { send, value, memo: { lastSent: send ? value : memo.lastSent, lastLocked: locked } };
}

/**
 * O-05：对手列显示的盘面——只有重摆模式内才用导入的假对手盘；退出重摆立即回到真实对手。
 */
export function bgCombatOppColumn<Card>(
  resimMode: boolean,
  resimOpp: readonly Card[] | null,
  opp: { turn: number; cards: readonly Card[] } | null,
): { turn: number; cards: readonly Card[] } | null {
  if (resimMode && resimOpp) return { turn: opp?.turn ?? 0, cards: resimOpp };
  return opp;
}

/**
 * O-12：主播遮罩位置必须是 0–1 比例；像素值误入（>1）不再静默回退默认而是报告非法，
 * 渲染层据此告警一次。{-1,-1} 是「用默认」哨兵，视为合法。
 */
export function ratioPosState(
  pos: { x: number; y: number } | undefined | null,
): 'default' | 'ratio' | 'invalid' {
  if (!pos) return 'default';
  if (pos.x < 0 || pos.y < 0) return 'default';
  if (pos.x <= 1 && pos.y <= 1) return 'ratio';
  return 'invalid';
}

/** O-14：联动键 Set 版（原位 patch 每行 O(1)） */
export function oppCreatedLinkKeySet(opp: {
  hand?: readonly OppLinkCard[];
  summoned?: readonly OppLinkCard[];
}): ReadonlySet<string> {
  return new Set(oppCreatedLinkKeys(opp));
}

export function cardLinkedToOppSet(cardId: string, linkKeys: ReadonlySet<string>): boolean {
  const key = stripSetPrefix(cardId);
  return !!key && linkKeys.has(key);
}
