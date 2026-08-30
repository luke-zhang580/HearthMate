/**
 * 竞技场逐 pick 评分（Firestone overlay 口径 + 透明卡组修正）。
 *
 * 三张候选只认内存侧车读到的 cardId，不从牌池或参考榜推断。
 * 分数只来自已拉取的 Firestone 公开统计；缺样本不下伪分、不推荐。
 */
import {
  ARENA_MIN_WR_SAMPLE,
  ARENA_OVERLAY_LOW_DATA,
  wilsonLowerBound,
  type ArenaCardCloudStat,
} from './cloudStats';
import { stripSetPrefix } from './hs/poolRules';
import { relatedSynergyHit } from './firestonePack';

export type ArenaStatsMode = 'normal' | 'underground';

/**
 * 普通/地下统计表不可交叉回退。mode 未知时仅 live 选秀可选用「当前有数据的那张表」。
 */
export function pickArenaCloudMap<T>(
  runMode: ArenaStatsMode | undefined,
  maps: { normal: Map<string, T> | null; underground: Map<string, T> | null },
  opts?: { fallbackWhenUnknown?: boolean },
): { map: Map<string, T> | null; statsMode?: ArenaStatsMode } {
  if (runMode === 'underground') return { map: maps.underground, statsMode: 'underground' };
  if (runMode === 'normal') return { map: maps.normal, statsMode: 'normal' };
  if (opts?.fallbackWhenUnknown) {
    if (maps.underground?.size) return { map: maps.underground, statsMode: 'underground' };
    if (maps.normal?.size) return { map: maps.normal, statsMode: 'normal' };
  }
  return { map: null };
}

/** Firestone 职业分表文件名（全小写）；与 cardClass 的映射见 arenaClassContext。 */
export const ARENA_CLASS_CONTEXTS = [
  'deathknight',
  'demonhunter',
  'druid',
  'hunter',
  'mage',
  'paladin',
  'priest',
  'rogue',
  'shaman',
  'warlock',
  'warrior',
] as const;

export type ArenaStatContext = 'global' | (typeof ARENA_CLASS_CONTEXTS)[number];

const CARD_CLASS_TO_CONTEXT: Record<string, (typeof ARENA_CLASS_CONTEXTS)[number]> = {
  DEATHKNIGHT: 'deathknight',
  DEMONHUNTER: 'demonhunter',
  DRUID: 'druid',
  HUNTER: 'hunter',
  MAGE: 'mage',
  PALADIN: 'paladin',
  PRIEST: 'priest',
  ROGUE: 'rogue',
  SHAMAN: 'shaman',
  WARLOCK: 'warlock',
  WARRIOR: 'warrior',
};

/** HERO_01..11 在卡库未就绪时的职业兜底（与炉石基础英雄编号一致）。 */
const HERO_NUM_TO_CLASS: Record<string, string> = {
  '01': 'WARRIOR',
  '02': 'SHAMAN',
  '03': 'ROGUE',
  '04': 'PALADIN',
  '05': 'HUNTER',
  '06': 'DRUID',
  '07': 'WARLOCK',
  '08': 'MAGE',
  '09': 'PRIEST',
  '10': 'DEMONHUNTER',
  '11': 'DEATHKNIGHT',
};

export function arenaHeroCardClass(
  heroCardId: string | undefined,
  lookupClass?: (id: string) => string | undefined,
): string | undefined {
  if (!heroCardId) return undefined;
  const fromDb = lookupClass?.(heroCardId)?.toUpperCase();
  if (fromDb && fromDb !== 'NEUTRAL') return fromDb;
  const num = /^HERO_(\d{2})/i.exec(heroCardId)?.[1];
  if (num && HERO_NUM_TO_CLASS[num]) return HERO_NUM_TO_CLASS[num];
  return fromDb && fromDb !== 'NEUTRAL' ? fromDb : undefined;
}

export function arenaClassContext(
  cardClass?: string,
): (typeof ARENA_CLASS_CONTEXTS)[number] | undefined {
  if (!cardClass) return undefined;
  const key = cardClass.toUpperCase().replace(/[^A-Z]/g, '');
  return CARD_CLASS_TO_CONTEXT[key];
}

export type ArenaStatBundle<T> = {
  global: Map<string, T> | null;
  byClass?: Map<string, Map<string, T>>;
};

/**
 * 职业分表优先（与 Firestone overlay 同源：mage.gz.json 等），缺表回退 global。
 */
export function pickArenaStatBundle<T>(opts: {
  runMode?: ArenaStatsMode;
  heroClass?: string;
  maps: { normal: ArenaStatBundle<T>; underground: ArenaStatBundle<T> };
  fallbackWhenUnknown?: boolean;
}): { map: Map<string, T> | null; statsMode?: ArenaStatsMode; statsContext?: ArenaStatContext } {
  const modePick = pickArenaCloudMap(
    opts.runMode,
    { normal: opts.maps.normal.global, underground: opts.maps.underground.global },
    { fallbackWhenUnknown: opts.fallbackWhenUnknown },
  );
  const mode = modePick.statsMode;
  if (!mode && !modePick.map) return { map: null };
  const bundle =
    mode === 'underground'
      ? opts.maps.underground
      : mode === 'normal'
        ? opts.maps.normal
        : undefined;
  const ctx = arenaClassContext(opts.heroClass);
  if (ctx && bundle?.byClass) {
    const classMap = bundle.byClass.get(ctx);
    if (classMap && classMap.size > 0) {
      return { map: classMap, statsMode: mode, statsContext: ctx };
    }
  }
  if (!modePick.map) return { map: null, statsMode: mode };
  return { map: modePick.map, statsMode: mode, statsContext: 'global' };
}

export function arenaListCloudMap<T>(
  done: boolean | undefined,
  observedMode: ArenaStatsMode | undefined,
  maps: { normal: Map<string, T> | null; underground: Map<string, T> | null },
): Map<string, T> | null {
  if (done) return null;
  return pickArenaCloudMap(observedMode, maps).map;
}

export function arenaPickedCardIds(picks: readonly { cardId: string }[] | undefined): string[] {
  return (picks ?? []).map((p) => p.cardId);
}

/**
 * 直播三选一的「已有牌」：权威牌集快照优先（含地下重抽后的整套），否则用 picks。
 * 历史每抓仍走顺序 picks，不走这里。
 */
export function arenaLiveDeckCardIds(
  run?: {
    picks?: readonly { cardId: string }[];
    deck?: readonly { cardId: string; count: number }[];
  } | null,
): string[] {
  if (!run) return [];
  if (run.deck && run.deck.length > 0) {
    const ids: string[] = [];
    for (const card of run.deck) {
      const n = Math.max(0, Math.min(30, Math.floor(Number(card.count) || 0)));
      for (let i = 0; i < n; i++) ids.push(card.cardId);
    }
    return ids;
  }
  return arenaPickedCardIds(run.picks);
}

/** 参考副标题职业：第一张非中立；全中立则 undefined（UI 走 arena.refNeutral） */
export function arenaRefKlass(
  refCards: readonly { klass?: string }[] | undefined,
): string | undefined {
  return refCards?.find((c) => c.klass && c.klass !== 'NEUTRAL')?.klass;
}

/**
 * 选秀中：Arena.log 非 DRAFTING 一律否；
 * 否则场景 DRAFT 或已有三选一（对局开始后由 panelVisible 关掉）。
 */
export function arenaDraftActive(
  scene?: string,
  offerCardsLen?: number,
  draftMode?: string | null,
): boolean {
  if (draftMode != null && draftMode !== '' && draftMode !== 'DRAFTING') return false;
  return scene === 'DRAFT' || (offerCardsLen ?? 0) > 0;
}

export function arenaDraftPanelVisible(drafting: boolean, inGame: boolean): boolean {
  return drafting && !inGame;
}

/** 主窗竞技场列表默认只渲染前 N 条 */
export const ARENA_LIST_LIMIT = 50;

export function arenaRunsToShow<T>(
  runs: readonly T[],
  showAll: boolean,
  limit = ARENA_LIST_LIMIT,
): T[] {
  return showAll || runs.length <= limit ? [...runs] : runs.slice(0, limit);
}

export function arenaShowMoreVisible(
  showAll: boolean,
  cacheLen: number,
  limit = ARENA_LIST_LIMIT,
): boolean {
  return !showAll && cacheLen > limit;
}

export function arenaHeroLabel(heroName?: string, heroCardId?: string): string | undefined {
  return heroName || heroCardId || undefined;
}

export function arenaActiveDraftRun<T extends { done?: boolean }>(
  run: T | undefined | null,
): T | undefined {
  return run && !run.done ? run : undefined;
}

export function arenaCurrentOffer<T>(
  runDone: boolean | undefined,
  runId: string,
  currentId: string | undefined,
  make: () => T,
): T | undefined {
  if (runDone || runId !== currentId) return undefined;
  return make();
}

/** 主窗竞技场页：直播三选一优先于 run 快照 */
export function arenaOfferPreferLive<T>(
  live: T | undefined | null,
  runOffer: T | undefined | null,
): T | undefined {
  return live ?? runOffer ?? undefined;
}

/**
 * 直播 offer 生命周期：有本帧内存候选用计算值；
 * 仅 DRAFT 场景允许回放上一帧（防侧车漏帧）；
 * Arena.log 非 DRAFTING（做好准备等）或离开 DRAFT 场景必须清空——
 * Mono 常残留上次 m_choices，不能只靠侧车候选。
 */
export function resolveArenaLiveOffer<T>(opts: {
  computed?: T;
  liveOffer?: T;
  hasMemoryDraft: boolean;
  scene?: string;
  draftMode?: string | null;
}): T | undefined {
  if (opts.draftMode != null && opts.draftMode !== '' && opts.draftMode !== 'DRAFTING') {
    return undefined;
  }
  if (opts.computed !== undefined) return opts.computed;
  if (opts.hasMemoryDraft) return undefined;
  if (opts.scene === 'DRAFT') return opts.liveOffer;
  return undefined;
}

/** overlay 胜率色阶：≥56 高 / ≥45 中 / 其余低 */
export function arenaOfferWrTone(wr: number): 'wr-high' | 'wr-mid' | 'wr-low' {
  if (wr >= 56) return 'wr-high';
  if (wr >= 45) return 'wr-mid';
  return 'wr-low';
}

const CARD_ID_RE = /^[A-Za-z][A-Za-z0-9_]{2,80}$/;
const HERO_POWER_RE = /^HERO_.*bp\d*$/i;

export interface ArenaOfferLookupCard {
  name?: string;
  cost?: number;
  cardClass?: string;
  classes?: string[];
  type?: string;
  races?: string[];
}

export type ArenaOfferLookup = (cardId: string) => ArenaOfferLookupCard | undefined;

export function arenaCardCost(cost: number | undefined | null): number {
  return cost ?? 0;
}

export function arenaOfferLookupFromCard(
  card:
    | {
        name: string;
        cost: number;
        cardClass?: string;
        classes?: string[];
        type?: string;
        races?: string[];
      }
    | undefined,
): ArenaOfferLookupCard | undefined {
  if (!card) return undefined;
  return {
    name: card.name,
    cost: card.cost,
    cardClass: card.cardClass,
    classes: card.classes,
    type: card.type,
    races: card.races,
  };
}

export interface ArenaOfferCard {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrKind?: 'deck' | 'drawn';
  n?: number;
  pickRate?: number;
  pickRateHighWins?: number;
  /** Firestone pickRateImpact = 高胜选率 − 0 胜选率（百分点） */
  pickRateImpact?: number;
  offeredN?: number;
  wrLowerBound?: number;
  playedWr?: number;
  playedN?: number;
  /** 入组胜率 − 职业平均（Firestone overlay deckImpact，百分点） */
  deckImpact?: number;
  /** 抽到胜率 − 职业平均 */
  drawnImpact?: number;
  /** 若选这张：职业胜率 + 当前卡组（含这张）平均 impact */
  projectedDeckScore?: number;
  /** 相对已选牌的透明修正（曲线 / 同族 / 重复 / 类型），不进入推荐分 */
  deckAdj?: number;
  rankScore?: number;
  recommended?: boolean;
  synergies?: string[];
  lowData?: boolean;
  /** Firestone overlay：礼包子卡 */
  isPackageCard?: boolean;
  /** 父选项 cardId（三选一里的那张礼包） */
  packageOf?: string;
}

export interface ArenaOfferVM {
  cards: ArenaOfferCard[];
  source: 'memory';
  statsMode?: 'normal' | 'underground';
  /** global = 全职业表；mage 等 = Firestone 职业分表 */
  statsContext?: ArenaStatContext;
  /** 职业平均入组胜率 0–100（Firestone class overview） */
  classWr?: number;
}

export function isArenaCardId(id: string): boolean {
  return CARD_ID_RE.test(id) && !HERO_POWER_RE.test(id);
}

/** 只接受恰好 3 张合法候选（与 HDT Choices.Count is 0 or 3 同闸）。 */
export function parseArenaDraftChoices(raw: unknown): string[] | null {
  if (!Array.isArray(raw) || raw.length !== 3) return null;
  const ids: string[] = [];
  for (const item of raw) {
    if (typeof item !== 'string') return null;
    const id = item.trim();
    if (!isArenaCardId(id)) return null;
    ids.push(id);
  }
  return ids;
}

const ARENA_PACKAGE_MAX = 12;

/**
 * 与三选一对齐的 3 组礼包子卡。
 * 结构必须是长度 3 的数组；单张非法 id 丢弃，不整表否决。
 */
export function parseArenaDraftPackages(raw: unknown): string[][] | null {
  if (!Array.isArray(raw) || raw.length !== 3) return null;
  const out: string[][] = [];
  for (const group of raw) {
    if (!Array.isArray(group) || group.length > ARENA_PACKAGE_MAX) return null;
    const ids: string[] = [];
    for (const item of group) {
      if (typeof item !== 'string') continue;
      const id = item.trim();
      if (isArenaCardId(id)) ids.push(id);
    }
    out.push(ids);
  }
  return out;
}

/** 礼包弹层列表（Firestone ArenaPackageCardOptions），1–16 张。 */
export function parseArenaPackagePopup(raw: unknown): string[] | null {
  if (!Array.isArray(raw) || raw.length < 1 || raw.length > 16) return null;
  const ids: string[] = [];
  for (const item of raw) {
    if (typeof item !== 'string') return null;
    const id = item.trim();
    if (!isArenaCardId(id)) return null;
    ids.push(id);
  }
  return ids;
}

export function flattenArenaOfferWithPackages(
  parents: ArenaOfferCard[],
  packages: string[][] | null | undefined,
  scoreChild: (cardId: string) => ArenaOfferCard,
): ArenaOfferCard[] {
  if (!packages || packages.length !== parents.length) return parents;
  const out: ArenaOfferCard[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < parents.length; i++) {
    const parent = parents[i]!;
    out.push(parent);
    seen.add(parent.cardId);
    for (const childId of packages[i] ?? []) {
      if (!childId || seen.has(childId)) continue;
      seen.add(childId);
      const child = scoreChild(childId);
      out.push({
        ...child,
        recommended: false,
        isPackageCard: true,
        packageOf: parent.cardId,
      });
    }
  }
  return out;
}

export function arenaHasDraftChoices(raw: unknown): boolean {
  return parseArenaDraftChoices(raw) != null;
}

export function arenaOfferCanBuild(
  cardIds: string[] | null | undefined,
  cardsDb: unknown,
): cardIds is string[] {
  return !!cardIds && !!cardsDb;
}

export function arenaCloudStatsOrEmpty<T>(map: Map<string, T> | null | undefined): Map<string, T> {
  return map ?? new Map();
}

/** 同一张卡在侧车 / 云表里可能带 CORE_、VAN_、Core_ 前缀。 */
export function arenaStatIdKeys(cardId: string): string[] {
  const id = cardId.trim();
  if (!id) return [];
  const stripped = stripSetPrefix(id);
  const keys = [id];
  if (stripped !== id) keys.push(stripped);
  for (const prefix of ['CORE_', 'Core_', 'VAN_'] as const) {
    const alt = `${prefix}${stripped}`;
    if (!keys.includes(alt)) keys.push(alt);
  }
  return keys;
}

export function lookupArenaStat(
  stats: Map<string, ArenaCardCloudStat>,
  cardId: string,
  rootId?: string,
): ArenaCardCloudStat | undefined {
  const ids = rootId && rootId !== cardId ? [cardId, rootId] : [cardId];
  for (const id of ids) {
    for (const key of arenaStatIdKeys(id)) {
      const row = stats.get(key);
      if (row) return row;
    }
  }
  return undefined;
}

function wrRow(
  st: ArenaCardCloudStat | undefined,
  minN = ARENA_MIN_WR_SAMPLE,
):
  | {
      wr: number;
      wrKind: 'deck' | 'drawn';
      n: number;
    }
  | undefined {
  if (!st) return undefined;
  const deckOk =
    st.deckWr != null &&
    Number.isFinite(st.deckWr) &&
    st.deckN != null &&
    Number.isFinite(st.deckN) &&
    st.deckN >= minN;
  if (deckOk) return { wr: st.deckWr!, wrKind: 'deck', n: st.deckN! };
  const drawnOk =
    st.drawnWr != null &&
    Number.isFinite(st.drawnWr) &&
    st.drawnN != null &&
    Number.isFinite(st.drawnN) &&
    st.drawnN >= minN;
  if (drawnOk) return { wr: st.drawnWr!, wrKind: 'drawn', n: st.drawnN! };
  return undefined;
}

/** 对局中把竞技场云表合成 meta.wr，供牌库行展示每抓/入组胜率 */
export function arenaStatsAsMeta(
  stats: Map<string, ArenaCardCloudStat> | null | undefined,
): Record<string, { wr: number; wrN: number; wrReliable: true; wrKind: 'deck' | 'drawn' }> {
  const out: Record<
    string,
    { wr: number; wrN: number; wrReliable: true; wrKind: 'deck' | 'drawn' }
  > = {};
  if (!stats) return out;
  for (const [id, st] of stats) {
    const wr = arenaCloudWr(st);
    if (!wr) continue;
    out[id] = { wr: wr.wr, wrN: wr.wrN, wrReliable: true, wrKind: wr.wrKind };
  }
  return out;
}

export function mergeArenaMetaInto<T extends { wr?: number; wrN?: number; wrReliable?: boolean }>(
  base: Record<string, T> | null | undefined,
  arena: Record<string, { wr: number; wrN: number; wrReliable: true }>,
): Record<string, T> | null {
  const arenaIds = Object.keys(arena);
  if (arenaIds.length === 0) return base ?? null;
  const out: Record<string, T> = { ...(base ?? {}) };
  for (const id of arenaIds) {
    const row = arena[id]!;
    out[id] = { ...(out[id] ?? ({} as T)), wr: row.wr, wrN: row.wrN, wrReliable: row.wrReliable };
  }
  return out;
}

/** 竞技场列表/选秀：deckWr 优先于 drawnWr，样本不足不下伪分 */
export function arenaCloudWr(
  st: ArenaCardCloudStat | undefined,
): { wr: number; wrN: number; wrKind: 'deck' | 'drawn' } | undefined {
  const row = wrRow(st);
  if (!row) return undefined;
  return { wr: row.wr, wrN: row.n, wrKind: row.wrKind };
}

export function withArenaCloudWr(
  cardId: string,
  name: string,
  cost: number,
  stats: Map<string, ArenaCardCloudStat> | null,
): {
  cardId: string;
  name: string;
  cost: number;
  wr?: number;
  wrN?: number;
  wrKind?: 'deck' | 'drawn';
} {
  const row: {
    cardId: string;
    name: string;
    cost: number;
    wr?: number;
    wrN?: number;
    wrKind?: 'deck' | 'drawn';
  } = { cardId, name, cost };
  if (!stats) return row;
  const wr = arenaCloudWr(lookupArenaStat(stats, cardId));
  if (wr) {
    row.wr = wr.wr;
    row.wrN = wr.wrN;
    row.wrKind = wr.wrKind;
  }
  return row;
}

function costOf(info: ArenaOfferLookupCard | undefined): number {
  return typeof info?.cost === 'number' && Number.isFinite(info.cost) ? info.cost : 0;
}

/** 0–1 / 2 / 3 / 4 / 5 / 6 / 7+ ；权重合计 1，贴近经典竞技场曲线。 */
export const ARENA_CURVE_WEIGHTS = [0.1, 0.16, 0.18, 0.16, 0.14, 0.12, 0.14] as const;

export function arenaCurveBin(cost: number): number {
  const c = Number.isFinite(cost) ? Math.max(0, Math.floor(cost)) : 0;
  if (c <= 1) return 0;
  if (c >= 7) return 6;
  return c - 1;
}

function clampAdj(n: number, lo: number, hi: number): number {
  if (n > hi) return hi;
  if (n < lo) return lo;
  return Math.round(n * 10) / 10;
}

/**
 * 透明卡组修正（加在 Wilson 入组胜率上，单位「胜率百分点」）。
 * 单卡强度仍以云端 deckWr 为准；这里只表达相对已有牌的曲线/重复/同族/类型。
 * 总修正限制在 ±2.5，避免盖过 3+ 点的单卡差距。
 */
export function arenaDeckAdj(
  cardId: string,
  info: ArenaOfferLookupCard | undefined,
  pickedCardIds: string[],
  lookup: ArenaOfferLookup,
): { adj: number; synergies: string[] } {
  if (!pickedCardIds.length) return { adj: 0, synergies: [] };
  const cost = costOf(info);
  const type = (info?.type ?? '').toUpperCase();
  const want = stripSetPrefix(cardId);
  let copies = 0;
  let minions = 0;
  const raceCounts = new Map<string, number>();
  const bins = [0, 0, 0, 0, 0, 0, 0];
  for (const picked of pickedCardIds) {
    if (stripSetPrefix(picked) === want) copies++;
    const p = lookup(picked);
    const pType = (p?.type ?? '').toUpperCase();
    if (pType === 'MINION') minions++;
    bins[arenaCurveBin(costOf(p))]++;
    for (const race of p?.races ?? []) {
      const key = race.toUpperCase();
      if (!key) continue;
      raceCounts.set(key, (raceCounts.get(key) ?? 0) + 1);
    }
  }
  const n = pickedCardIds.length;
  const nextN = n + 1;
  const bin = arenaCurveBin(cost);
  const expected = nextN * ARENA_CURVE_WEIGHTS[bin];
  let adj = clampAdj((expected - (bins[bin] + 1)) * 0.9, -1.2, 1.2);

  if (copies >= 2) adj -= 2.2;
  else if (copies === 1) adj -= 0.9;

  const synergies: string[] = [];
  for (const race of info?.races ?? []) {
    const key = race.toUpperCase();
    if (!key) continue;
    const have = raceCounts.get(key) ?? 0;
    if (have >= 3) {
      adj += 1.4;
      synergies.push(key);
    } else if (have === 2) {
      adj += 0.9;
      synergies.push(key);
    } else if (have === 1) {
      adj += 0.35;
      synergies.push(key);
    }
  }

  if (n >= 6) {
    const ratio = minions / n;
    if (type === 'MINION' && ratio < 0.45) adj += 0.5;
    else if (type === 'SPELL' && ratio > 0.72) adj += 0.4;
  }

  return { adj: clampAdj(adj, -2.5, 2.5), synergies };
}

/**
 * 直播三选一查表：职业分表有这条就用（Firestone overlay 不走 getStatsFor 的 drawn<200 回退）。
 * 职业表缺卡才回退 global。
 */
export function lookupArenaStatForOffer(
  cardId: string,
  stats: Map<string, ArenaCardCloudStat>,
  globalStats?: Map<string, ArenaCardCloudStat> | null,
  rootId?: string,
): { stat?: ArenaCardCloudStat; usedGlobal: boolean } {
  const local = lookupArenaStat(stats, cardId, rootId);
  if (local) return { stat: local, usedGlobal: false };
  if (globalStats) {
    const fallback = lookupArenaStat(globalStats, cardId, rootId);
    if (fallback) return { stat: fallback, usedGlobal: true };
  }
  return { stat: undefined, usedGlobal: false };
}

/** 选后卡组 impact 只用入组胜率（Firestone draft-manager）；缺入组样本不加伪 0。 */
function includedDeckWr(st: ArenaCardCloudStat | undefined): number | undefined {
  if (
    st?.deckWr != null &&
    Number.isFinite(st.deckWr) &&
    st.deckN != null &&
    Number.isFinite(st.deckN) &&
    st.deckN > 0
  ) {
    return st.deckWr;
  }
  return undefined;
}

/** Firestone overlay 有分母就展示；推荐另走样本门槛。 */
const OVERLAY_WR_MIN_N = 1;

export function arenaOfferRecommendable(card: Pick<ArenaOfferCard, 'wr' | 'n'>): boolean {
  return card.wr != null && Number.isFinite(card.wr) && (card.n ?? 0) >= ARENA_MIN_WR_SAMPLE;
}

export function scoreArenaOffer(opts: {
  cardIds: string[];
  pickedCardIds: string[];
  stats: Map<string, ArenaCardCloudStat>;
  globalStats?: Map<string, ArenaCardCloudStat> | null;
  classWinrate?: number;
  lookup: ArenaOfferLookup;
  rootOf?: (cardId: string) => string | undefined;
  relatedIdsOf?: (cardId: string) => readonly string[] | undefined;
}): ArenaOfferCard[] {
  const classWr =
    opts.classWinrate != null && Number.isFinite(opts.classWinrate) ? opts.classWinrate : undefined;
  const existingImpacts: number[] = [];
  if (classWr != null) {
    for (const id of opts.pickedCardIds) {
      const { stat } = lookupArenaStatForOffer(id, opts.stats, opts.globalStats, opts.rootOf?.(id));
      const wr = includedDeckWr(stat);
      if (wr != null) existingImpacts.push(wr - classWr);
    }
  }

  const cards: ArenaOfferCard[] = opts.cardIds.map((cardId) => {
    const info = opts.lookup(cardId);
    const { stat: st } = lookupArenaStatForOffer(
      cardId,
      opts.stats,
      opts.globalStats,
      opts.rootOf?.(cardId),
    );
    const wr = wrRow(st, OVERLAY_WR_MIN_N);
    const row: ArenaOfferCard = {
      cardId,
      name: info?.name || cardId,
      cost: costOf(info),
    };
    if (wr) {
      row.wr = wr.wr;
      row.wrKind = wr.wrKind;
      row.n = wr.n;
      row.wrLowerBound = wilsonLowerBound(wr.wr, wr.n);
      const { adj, synergies } = arenaDeckAdj(cardId, info, opts.pickedCardIds, opts.lookup);
      let deckAdj = adj;
      if (opts.relatedIdsOf && relatedSynergyHit(cardId, opts.pickedCardIds, opts.relatedIdsOf)) {
        deckAdj = clampAdj(deckAdj + 0.6, -2.5, 2.5);
        synergies.push('RELATED');
      }
      if (deckAdj) row.deckAdj = deckAdj;
      if (synergies.length) row.synergies = synergies;
      if (classWr != null) {
        // Firestone 卡下同时展示「抽到影响 / 对套牌影响」；入组影响不依赖主数字 wrKind
        const deckWr = includedDeckWr(st);
        if (deckWr != null) row.deckImpact = Math.round((deckWr - classWr) * 10) / 10;
        else if (wr.wrKind === 'deck') row.deckImpact = Math.round((wr.wr - classWr) * 10) / 10;
        if (st?.drawnWr != null && Number.isFinite(st.drawnWr)) {
          row.drawnImpact = Math.round((st.drawnWr - classWr) * 10) / 10;
        }
        const selfImpact = (deckWr ?? wr.wr) - classWr;
        const impacts = [...existingImpacts, selfImpact];
        const avg = impacts.reduce((a, b) => a + b, 0) / impacts.length;
        row.projectedDeckScore = Math.round((classWr + avg) * 10) / 10;
      }
      // Firestone overlay 主数字是入组/抽到胜率；推荐看 impact，没有职业均场则看胜率。
      row.rankScore = row.projectedDeckScore ?? wr.wr;
    }
    if (
      st?.playedWr != null &&
      Number.isFinite(st.playedWr) &&
      st.playedN != null &&
      Number.isFinite(st.playedN) &&
      st.playedN >= ARENA_MIN_WR_SAMPLE
    ) {
      row.playedWr = st.playedWr;
      row.playedN = st.playedN;
    }
    if (st?.pickRate != null && Number.isFinite(st.pickRate)) row.pickRate = st.pickRate;
    if (st?.pickRateHighWins != null && Number.isFinite(st.pickRateHighWins)) {
      row.pickRateHighWins = st.pickRateHighWins;
    }
    if (row.pickRate != null && row.pickRateHighWins != null) {
      row.pickRateImpact = Math.round((row.pickRateHighWins - row.pickRate) * 10) / 10;
    }
    if (st?.offeredN != null && Number.isFinite(st.offeredN) && st.offeredN > 0) {
      row.offeredN = st.offeredN;
    }
    const dataPoints = st?.inStartingDeck ?? st?.deckN ?? st?.drawnN;
    if (dataPoints != null && dataPoints < ARENA_OVERLAY_LOW_DATA) row.lowData = true;
    return row;
  });

  let best = -1;
  let bestReliable = -1;
  let bestKind = -1;
  let bestScore = Number.NEGATIVE_INFINITY;
  let bestN = -1;
  let bestWr = -1;
  for (let i = 0; i < cards.length; i++) {
    const card = cards[i];
    if (!arenaOfferRecommendable(card)) continue;
    const reliable = card.lowData ? 0 : 1;
    const kind = card.wrKind === 'deck' ? 1 : 0;
    const score =
      card.projectedDeckScore ?? (card.deckImpact != null ? card.deckImpact : undefined) ?? card.wr;
    if (score == null || !Number.isFinite(score)) continue;
    const n = card.n ?? 0;
    const wr = card.wr ?? 0;
    const impact = card.pickRateImpact ?? Number.NEGATIVE_INFINITY;
    const better =
      reliable > bestReliable ||
      (reliable === bestReliable &&
        (kind > bestKind ||
          (kind === bestKind &&
            (score > bestScore + 1e-9 ||
              (Math.abs(score - bestScore) <= 1e-9 &&
                (n > bestN ||
                  (n === bestN &&
                    (wr > bestWr ||
                      (wr === bestWr &&
                        impact > (cards[best]?.pickRateImpact ?? Number.NEGATIVE_INFINITY))))))))));
    if (better) {
      bestReliable = reliable;
      bestKind = kind;
      bestScore = score;
      bestN = n;
      bestWr = wr;
      best = i;
    }
  }
  if (best >= 0) cards[best].recommended = true;
  return cards;
}

/** 单张已选牌相对「它被选时的已有牌」打分；不标推荐（历史每抓，不是本手三选一）。 */
export function scoreArenaPickAgainstDeck(opts: {
  cardId: string;
  name?: string;
  pickedCardIds: string[];
  stats: Map<string, ArenaCardCloudStat>;
  globalStats?: Map<string, ArenaCardCloudStat> | null;
  classWinrate?: number;
  lookup: ArenaOfferLookup;
  rootOf?: (cardId: string) => string | undefined;
  relatedIdsOf?: (cardId: string) => readonly string[] | undefined;
}): ArenaOfferCard {
  const [row] = scoreArenaOffer({
    cardIds: [opts.cardId],
    pickedCardIds: opts.pickedCardIds,
    stats: opts.stats,
    globalStats: opts.globalStats,
    classWinrate: opts.classWinrate,
    lookup: opts.lookup,
    rootOf: opts.rootOf,
    relatedIdsOf: opts.relatedIdsOf,
  });
  const card = row ?? {
    cardId: opts.cardId,
    name: opts.name || opts.cardId,
    cost: 0,
  };
  return {
    ...card,
    name: opts.name || card.name,
    recommended: false,
  };
}

/** 按选牌顺序逐张打分：第 i 张只看见 0..i-1，与当时三选一的卡组修正同口径。 */
export function scoreArenaPicksSequential(opts: {
  picks: readonly { cardId: string; name?: string }[];
  stats: Map<string, ArenaCardCloudStat>;
  globalStats?: Map<string, ArenaCardCloudStat> | null;
  classWinrate?: number;
  lookup: ArenaOfferLookup;
  rootOf?: (cardId: string) => string | undefined;
  relatedIdsOf?: (cardId: string) => readonly string[] | undefined;
}): ArenaOfferCard[] {
  const seen: string[] = [];
  const out: ArenaOfferCard[] = [];
  for (const pick of opts.picks) {
    out.push(
      scoreArenaPickAgainstDeck({
        cardId: pick.cardId,
        name: pick.name,
        pickedCardIds: seen,
        stats: opts.stats,
        globalStats: opts.globalStats,
        classWinrate: opts.classWinrate,
        lookup: opts.lookup,
        rootOf: opts.rootOf,
        relatedIdsOf: opts.relatedIdsOf,
      }),
    );
    seen.push(pick.cardId);
  }
  return out;
}
