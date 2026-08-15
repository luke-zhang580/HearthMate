/**
 * 竞技场逐 pick 评分（Firestone overlay 口径 + 透明卡组修正）。
 *
 * 三张候选只认内存侧车读到的 cardId，不从牌池或参考榜推断。
 * 分数只来自已拉取的 Firestone 公开统计；缺样本不下伪分、不推荐。
 */
import { ARENA_MIN_WR_SAMPLE, wilsonLowerBound, type ArenaCardCloudStat } from './cloudStats';
import { stripSetPrefix } from './hs/poolRules';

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
  offeredN?: number;
  wrLowerBound?: number;
  /** 相对已选牌的透明修正（曲线缺口 / 同族 / 重复），不是私有 AI 分 */
  deckAdj?: number;
  rankScore?: number;
  recommended?: boolean;
  synergies?: string[];
}

export interface ArenaOfferVM {
  cards: ArenaOfferCard[];
  source: 'memory';
  statsMode?: 'normal' | 'underground';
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

export function arenaHasDraftChoices(raw: unknown): boolean {
  return parseArenaDraftChoices(raw) != null;
}

export function arenaOfferCanBuild(
  cardIds: string[] | null | undefined,
  cardsDb: unknown,
): cardIds is string[] {
  return !!cardIds && !!cardsDb;
}

export function arenaCloudStatsOrEmpty<T>(
  map: Map<string, T> | null | undefined,
): Map<string, T> {
  return map ?? new Map();
}

export function lookupArenaStat(
  stats: Map<string, ArenaCardCloudStat>,
  cardId: string,
): ArenaCardCloudStat | undefined {
  const direct = stats.get(cardId);
  if (direct) return direct;
  const stripped = stripSetPrefix(cardId);
  if (stripped !== cardId) {
    const row = stats.get(stripped);
    if (row) return row;
  }
  const core = stats.get(`CORE_${stripped}`);
  if (core) return core;
  return stats.get(`Core_${stripped}`);
}

function wrRow(st: ArenaCardCloudStat | undefined): {
  wr: number;
  wrKind: 'deck' | 'drawn';
  n: number;
} | undefined {
  if (!st) return undefined;
  const deckOk =
    st.deckWr != null &&
    Number.isFinite(st.deckWr) &&
    st.deckN != null &&
    Number.isFinite(st.deckN) &&
    st.deckN >= ARENA_MIN_WR_SAMPLE;
  if (deckOk) return { wr: st.deckWr!, wrKind: 'deck', n: st.deckN! };
  const drawnOk =
    st.drawnWr != null &&
    Number.isFinite(st.drawnWr) &&
    st.drawnN != null &&
    Number.isFinite(st.drawnN) &&
    st.drawnN >= ARENA_MIN_WR_SAMPLE;
  if (drawnOk) return { wr: st.drawnWr!, wrKind: 'drawn', n: st.drawnN! };
  return undefined;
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

/** 曲线缺口仅随从 +1.5；同族≥3 +2；已有≥2 张 −3（不再与曲线叠）。修正有上限，且无胜率样本时不生效。 */
export function arenaDeckAdj(
  cardId: string,
  info: ArenaOfferLookupCard | undefined,
  pickedCardIds: string[],
  lookup: ArenaOfferLookup,
): { adj: number; synergies: string[] } {
  if (!pickedCardIds.length) return { adj: 0, synergies: [] };
  const cost = costOf(info);
  let sameCost = 0;
  let copies = 0;
  const raceCounts = new Map<string, number>();
  const want = stripSetPrefix(cardId);
  for (const picked of pickedCardIds) {
    if (stripSetPrefix(picked) === want) copies++;
    const p = lookup(picked);
    if (costOf(p) === cost) sameCost++;
    for (const race of p?.races ?? []) {
      const key = race.toUpperCase();
      if (!key) continue;
      raceCounts.set(key, (raceCounts.get(key) ?? 0) + 1);
    }
  }
  let adj = 0;
  if (copies >= 2) adj -= 3;
  else if ((info?.type ?? '').toUpperCase() === 'MINION' && cost >= 1 && cost <= 4 && sameCost < 2) {
    adj += 1.5;
  }
  const synergies: string[] = [];
  for (const race of info?.races ?? []) {
    const key = race.toUpperCase();
    if ((raceCounts.get(key) ?? 0) >= 3) {
      adj += 2;
      synergies.push(key);
    }
  }
  if (adj > 4) adj = 4;
  if (adj < -3) adj = -3;
  return { adj, synergies };
}

export function scoreArenaOffer(opts: {
  cardIds: string[];
  pickedCardIds: string[];
  stats: Map<string, ArenaCardCloudStat>;
  lookup: ArenaOfferLookup;
}): ArenaOfferCard[] {
  const cards: ArenaOfferCard[] = opts.cardIds.map((cardId) => {
    const info = opts.lookup(cardId);
    const st = lookupArenaStat(opts.stats, cardId);
    const wr = wrRow(st);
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
      if (adj) row.deckAdj = adj;
      if (synergies.length) row.synergies = synergies;
      row.rankScore = row.wrLowerBound + adj;
    }
    if (st?.pickRate != null && Number.isFinite(st.pickRate)) row.pickRate = st.pickRate;
    if (st?.offeredN != null && Number.isFinite(st.offeredN) && st.offeredN > 0) {
      row.offeredN = st.offeredN;
    }
    return row;
  });

  let best = -1;
  let bestScore = Number.NEGATIVE_INFINITY;
  for (let i = 0; i < cards.length; i++) {
    const score = cards[i].rankScore;
    if (score == null || !Number.isFinite(score)) continue;
    if (score > bestScore) {
      bestScore = score;
      best = i;
    }
  }
  if (best >= 0) cards[best].recommended = true;
  return cards;
}
