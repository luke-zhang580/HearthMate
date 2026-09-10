/**
 * 关联牌解析（抽牌池 / 减费联动 / 生成池纯函数）。
 * Tracker 只负责喂对局状态；规则与匹配不依赖 Tracker 私有字段。
 */
import type { CardData } from './cards';
import { compareCardName } from './collate';
import {
  cardMatchesDeckAffect,
  deckAffectOf,
  type DeckAffectKind,
  type DeckAffectRule,
} from './hs/deckAffect';
import { cardMatchesGenPool, cardMatchesGenPoolShape, type GenPoolFilter } from './hs/outFinder';
import { oracleBaseId, type OracleKind } from './hs/oracles';
import { cardMatchesDrawPool, drawPoolOf, type DrawPoolFilter } from './hs/poolRules';
import { stripSetPrefix } from '../shared/cardId.js';
import type { DeckEntry, GraveEntry, GraveKind } from './trackerModel';

export function sortRelatedCards(cards: CardData[]): CardData[] {
  return [...cards].sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
}

/** 已导入卡组中 remaining>0 且符合抽牌过滤的牌（不猜测未知离库）。 */
export function remainingDrawPoolCards(
  entries: Iterable<DeckEntry>,
  getByDbf: (dbfId: number) => CardData | undefined,
  filter: DrawPoolFilter,
): CardData[] {
  const cards: CardData[] = [];
  for (const e of entries) {
    if (e.remaining <= 0) continue;
    const c = getByDbf(e.dbfId);
    if (c && cardMatchesDrawPool(c, filter)) cards.push(c);
  }
  return sortRelatedCards(cards);
}

/** 当前手牌中仍受减费/加成影响的牌。 */
export function handAffectCards(
  handIds: Iterable<string>,
  getCard: (cardId: string) => CardData | undefined,
  filter: DeckAffectRule,
): CardData[] {
  const cards: CardData[] = [];
  const seen = new Set<string>();
  for (const id of handIds) {
    if (!id || seen.has(id)) continue;
    const c = getCard(id);
    if (c && cardMatchesDeckAffect(c, filter)) {
      seen.add(id);
      cards.push(c);
    }
  }
  return sortRelatedCards(cards);
}

export type DeckAffectRelated = {
  kind: 'affected' | 'drawpool';
  affectKind?: DeckAffectKind;
  cards: CardData[];
};

/**
 * 手牌减费/加成优先于抽牌池（同一张卡两套目标时，点它应先看到被改费/加成的牌）。
 * 返回 undefined 表示不是减费/抽牌查询卡，调用方继续走 genpool/oracle。
 */
export function resolveDeckAffectRelated(opts: {
  cardId: string;
  hasImportedDeck: boolean;
  remainingDraw: (filter: DrawPoolFilter) => CardData[];
  handCards: (filter: DeckAffectRule) => CardData[];
}): DeckAffectRelated | null | undefined {
  const affect = deckAffectOf(opts.cardId);
  const drawFilter = drawPoolOf(opts.cardId);
  if (affect?.source === 'hand') {
    const cards = opts.handCards(affect);
    if (cards.length > 0) return { kind: 'affected', affectKind: affect.affect, cards };
    if (drawFilter && opts.hasImportedDeck) {
      return { kind: 'drawpool', cards: opts.remainingDraw(drawFilter) };
    }
    return null;
  }
  if (drawFilter) {
    if (!opts.hasImportedDeck) return null;
    return {
      kind: 'drawpool',
      cards: opts.remainingDraw(drawFilter),
      ...(affect ? { affectKind: affect.affect } : {}),
    };
  }
  if (affect?.source === 'deck') {
    if (!opts.hasImportedDeck) return null;
    const cards = opts.remainingDraw(affect);
    if (cards.length === 0) return null;
    return { kind: 'affected', affectKind: affect.affect, cards };
  }
  return undefined;
}

export function genPoolCostBuckets(cards: CardData[]): Record<string, number> {
  const costBuckets: Record<string, number> = {};
  for (const card of cards) {
    const cost = String(Math.max(0, Math.floor(card.cost)));
    costBuckets[cost] = (costBuckets[cost] ?? 0) + 1;
  }
  return costBuckets;
}

export function excludeGenPoolSelf(
  cardId: string,
  filter: GenPoolFilter,
  cards: CardData[],
): CardData[] {
  if (filter.excludeSelf === false) return cards;
  const source = stripSetPrefix(cardId);
  return cards.filter((card) => stripSetPrefix(card.id) !== source);
}

export function sortGenPool(cards: CardData[]): CardData[] {
  return sortRelatedCards(cards);
}

/**
 * 对局内集合：无职业限定时只做形态匹配（不按玩家职业+中立裁剪）；
 * classOnly / excludePlayerClass / poolClasses 仍要职业，走完整匹配。
 */
export function zoneMatchesGenPool(card: CardData, filter: GenPoolFilter, klass?: string): boolean {
  const classLocked = !!(
    filter.classOnly ||
    filter.excludePlayerClass ||
    (filter.poolClasses && filter.poolClasses.length > 0)
  );
  if (classLocked) {
    return cardMatchesGenPool(card, { ...filter, source: undefined, anyClass: undefined }, klass);
  }
  return cardMatchesGenPoolShape(card, { ...filter, source: undefined });
}

/** 对局内集合的相对过滤器：最高费 / 前 N 张不同卡。 */
export function refineDiedGenPool(cards: CardData[], filter: GenPoolFilter): CardData[] {
  let out = cards;
  if (filter.highestCost && out.length > 0) {
    const max = Math.max(...out.map((c) => c.cost));
    out = out.filter((c) => c.cost === max);
  }
  const n = filter.highestDistinct;
  if (n != null && Number.isFinite(n) && n > 0) {
    const take = Math.min(Math.floor(n), out.length);
    out = [...out]
      .sort((a, b) => b.cost - a.cost || compareCardName(a.name, b.name))
      .slice(0, take);
  }
  return out;
}

/** 已亡集合：对手回合 + 当前你的回合（「上一回合之后」）。 */
export function diedAfterMyLastTurn(
  turns: number[] | undefined,
  gameTurn: number,
  myTurn: boolean,
): boolean {
  if (!turns || turns.length === 0) return false;
  const minTurn = myTurn ? Math.max(1, gameTurn - 1) : gameTurn;
  return turns.some((x) => x >= minTurn);
}

export function lastPlayedTurnOf(
  side: 'me' | 'opp',
  gameTurn: number,
  myTurn: boolean,
): number | null {
  if (gameTurn < 1) return null;
  const last =
    side === 'me' ? (myTurn ? gameTurn - 2 : gameTurn - 1) : myTurn ? gameTurn - 1 : gameTurn - 2;
  return last >= 1 ? last : null;
}

export function collectGraveGenPoolCards(
  map: Map<string, GraveEntry>,
  filter: GenPoolFilter,
  klass: string | undefined,
  kind: GraveKind,
  opts: {
    gameTurn: number;
    myTurn: boolean;
    getCard: (cardId: string) => CardData | undefined;
  },
): CardData[] {
  const matched: { card: CardData; lastSeq: number }[] = [];
  const seen = new Set<string>();
  for (const e of map.values()) {
    if (e.kind !== kind) continue;
    if (kind === 'died') {
      if (filter.diedThisTurn && !(e.diedTurns ?? []).includes(opts.gameTurn)) continue;
      if (
        filter.diedAfterMyLastTurn &&
        !diedAfterMyLastTurn(e.diedTurns, opts.gameTurn, opts.myTurn)
      ) {
        continue;
      }
    }
    const c = opts.getCard(e.cardId);
    if (!c || seen.has(c.id) || !zoneMatchesGenPool(c, filter, klass)) continue;
    seen.add(c.id);
    matched.push({ card: c, lastSeq: e.lastSeq ?? 0 });
  }
  let picked = matched;
  if (kind === 'died' && filter.lastDied) {
    if (picked.length === 0) return [];
    const maxSeq = Math.max(...picked.map((x) => x.lastSeq));
    if (maxSeq <= 0) return [];
    picked = picked.filter((x) => x.lastSeq === maxSeq);
  }
  return sortGenPool(
    refineDiedGenPool(
      picked.map((x) => x.card),
      filter,
    ),
  );
}

export function oracleCardsFromIds<K extends OracleKind>(
  oracleKind: K,
  ids: string[],
  getCard: (cardId: string) => CardData | undefined,
): { kind: 'oracle'; oracleKind: K; cards: CardData[]; unknownCount?: number } {
  const keepDupes = oracleKind === 'held3' || oracleKind === 'fizzle';
  const preserveOrder = oracleKind === 'fizzle';
  const cards: CardData[] = [];
  const seen = new Set<string>();
  let unknownCount = 0;
  for (const id of ids) {
    if (!id) {
      unknownCount++;
      continue;
    }
    const card = getCard(id);
    if (!card) {
      unknownCount++;
      continue;
    }
    if (!keepDupes && seen.has(card.id)) continue;
    seen.add(card.id);
    cards.push(card);
  }
  if (!preserveOrder) cards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
  return {
    kind: 'oracle',
    oracleKind,
    cards,
    ...(unknownCount > 0 ? { unknownCount } : {}),
  };
}

export function tessOracleCards(
  myPlayed: Iterable<[string, number]>,
  myKlass: string,
  getCard: (cardId: string) => CardData | undefined,
): { kind: 'oracle'; oracleKind: 'tess'; cards: CardData[]; unknownCount?: number } {
  const cards: CardData[] = [];
  const seen = new Set<string>();
  let unknownCount = 0;
  for (const [id, n] of myPlayed) {
    if (n <= 0) continue;
    const c = getCard(id);
    const classes = c?.classes?.filter(Boolean) ?? [];
    const klass = c?.cardClass;
    if (!c || (!klass && classes.length === 0)) {
      unknownCount += n;
      continue;
    }
    if (classes.length > 0 ? classes.includes(myKlass) : klass === 'NEUTRAL' || klass === myKlass) {
      continue;
    }
    if (seen.has(c.id)) continue;
    seen.add(c.id);
    cards.push(c);
  }
  return {
    kind: 'oracle',
    oracleKind: 'tess',
    cards: sortRelatedCards(cards),
    ...(unknownCount > 0 ? { unknownCount } : {}),
  };
}

/** Mixtape：同一张卡（剥 CORE_/VAN_ 后同 id）只列一次，X 与 CORE_X 不再各成一条（C-19）。 */
export function mixtapeOracleCards(
  oppPlayed: Iterable<[string, number]>,
  getCard: (cardId: string) => CardData | undefined,
): { kind: 'oracle'; oracleKind: 'mixtape'; cards: CardData[]; unknownCount?: number } {
  const cards: CardData[] = [];
  const seen = new Set<string>();
  let unknownCount = 0;
  for (const [id, n] of oppPlayed) {
    if (n <= 0) continue;
    const card = getCard(id);
    if (!card) {
      unknownCount += n;
      continue;
    }
    const key = stripSetPrefix(card.id);
    if (seen.has(key)) continue;
    seen.add(key);
    cards.push(card);
  }
  return {
    kind: 'oracle',
    oracleKind: 'mixtape',
    cards: sortRelatedCards(cards),
    ...(unknownCount > 0 ? { unknownCount } : {}),
  };
}

export function fizzleHandPreview(handIds: Iterable<string>): string[] {
  const ids: string[] = [];
  let skipped = false;
  for (const id of handIds) {
    if (!skipped && oracleBaseId(id) === 'ETC_113') {
      skipped = true;
      continue;
    }
    ids.push(id);
  }
  return ids;
}
