/**
 * 卡牌履历：卡组库 ∪ 战绩已用牌。不是游戏收藏内存扫描。
 */
export interface CollectionLedgerCard {
  cardId: string;
  name: string;
  cost: number;
  dbfId?: number;
  cardClass?: string;
  rarity?: string;
  type?: string;
  fromDecks: number;
  fromMatches: number;
}

export interface CollectionLedger {
  cards: CollectionLedgerCard[];
  deckCount: number;
  matchCount: number;
}

export function buildCollectionLedger(opts: {
  decks: readonly { cards?: readonly { cardId?: string; dbfId?: number; name?: string; cost?: number }[] }[];
  matches: readonly {
    myPlayed?: readonly { cardId: string; name: string; count: number }[];
    oppPlayed?: readonly { cardId: string; name: string; count: number }[];
  }[];
  lookup?: (
    cardId: string,
  ) =>
    | {
        name?: string;
        cost?: number;
        dbfId?: number;
        cardClass?: string;
        rarity?: string;
        type?: string;
      }
    | undefined;
}): CollectionLedger {
  const map = new Map<string, CollectionLedgerCard>();
  const touch = (
    cardId: string,
    name: string,
    cost: number,
    dbfId: number | undefined,
    which: 'fromDecks' | 'fromMatches',
    n: number,
    extra?: { cardClass?: string; rarity?: string; type?: string },
  ): void => {
    if (!cardId) return;
    const cur = map.get(cardId) ?? {
      cardId,
      name: name || cardId,
      cost,
      ...(dbfId ? { dbfId } : {}),
      ...(extra?.cardClass ? { cardClass: extra.cardClass } : {}),
      ...(extra?.rarity ? { rarity: extra.rarity } : {}),
      ...(extra?.type ? { type: extra.type } : {}),
      fromDecks: 0,
      fromMatches: 0,
    };
    if (!cur.name || cur.name === cur.cardId) cur.name = name || cur.name;
    if (!cur.cost && cost) cur.cost = cost;
    if (!cur.dbfId && dbfId) cur.dbfId = dbfId;
    if (!cur.cardClass && extra?.cardClass) cur.cardClass = extra.cardClass;
    if (!cur.rarity && extra?.rarity) cur.rarity = extra.rarity;
    if (!cur.type && extra?.type) cur.type = extra.type;
    cur[which] += n;
    map.set(cardId, cur);
  };
  for (const deck of opts.decks) {
    for (const c of deck.cards ?? []) {
      const id = c.cardId ?? '';
      const info = id ? opts.lookup?.(id) : undefined;
      touch(
        id,
        c.name ?? info?.name ?? id,
        c.cost ?? info?.cost ?? 0,
        c.dbfId ?? info?.dbfId,
        'fromDecks',
        1,
        info,
      );
    }
  }
  for (const m of opts.matches) {
    for (const side of [m.myPlayed, m.oppPlayed]) {
      for (const c of side ?? []) {
        const info = opts.lookup?.(c.cardId);
        touch(
          c.cardId,
          c.name || info?.name || c.cardId,
          info?.cost ?? 0,
          info?.dbfId,
          'fromMatches',
          c.count,
          info,
        );
      }
    }
  }
  const cards = [...map.values()].sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
  return { cards, deckCount: opts.decks.length, matchCount: opts.matches.length };
}

export const BASIC_HERO_CARD_ID: Record<string, string> = {
  WARRIOR: 'HERO_01',
  SHAMAN: 'HERO_02',
  ROGUE: 'HERO_03',
  PALADIN: 'HERO_04',
  HUNTER: 'HERO_05',
  DRUID: 'HERO_06',
  WARLOCK: 'HERO_07',
  MAGE: 'HERO_08',
  PRIEST: 'HERO_09',
  DEMONHUNTER: 'HERO_10',
  DEATHKNIGHT: 'HERO_11',
};

export function heroDbfForClass(
  klass: string | undefined,
  lookup: (cardId: string) => { dbfId?: number } | undefined,
): number | undefined {
  if (!klass) return undefined;
  const id = BASIC_HERO_CARD_ID[klass.toUpperCase()];
  return id ? lookup(id)?.dbfId : undefined;
}

/** 把战绩已打出牌转成组卡条目（张数夹到 1–2，便于编码卡组码） */
export function playedToDeckCards(
  played: readonly { cardId: string; count: number }[],
  lookup: (cardId: string) => { dbfId?: number } | undefined,
): [number, number][] {
  const out: [number, number][] = [];
  for (const p of played) {
    const dbf = lookup(p.cardId)?.dbfId;
    if (!dbf) continue;
    out.push([dbf, Math.max(1, Math.min(2, p.count))]);
  }
  return out;
}
