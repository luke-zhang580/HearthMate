/**
 * 对手手牌 / 衍生物上的机制标记与可能牌池裁剪。
 * 只收录对记牌有用的关键词，芯片上最多 3 个。
 */
import { POSSIBLE_POOL_MAX } from './firestonePack';
import { compareCardName, compareKey } from './collate';

export const TRACKED_MECHANICS = [
  'TAUNT',
  'DEATHRATTLE',
  'DIVINE_SHIELD',
  'POISONOUS',
  'LIFESTEAL',
  'RUSH',
  'CHARGE',
  'STEALTH',
  'SECRET',
  'REBORN',
  'WINDFURY',
  'DISCOVER',
  'OVERLOAD',
  'COMBO',
  'OUTCAST',
  'FORGE',
  'TRADEABLE',
  'TITAN',
] as const;

export type TrackedMechanic = (typeof TRACKED_MECHANICS)[number];

const TRACKED_SET: ReadonlySet<string> = new Set(TRACKED_MECHANICS);

export const MARKER_I18N: Record<TrackedMechanic, string> = {
  TAUNT: 'marker.TAUNT',
  DEATHRATTLE: 'marker.DEATHRATTLE',
  DIVINE_SHIELD: 'marker.DIVINE_SHIELD',
  POISONOUS: 'marker.POISONOUS',
  LIFESTEAL: 'marker.LIFESTEAL',
  RUSH: 'marker.RUSH',
  CHARGE: 'marker.CHARGE',
  STEALTH: 'marker.STEALTH',
  SECRET: 'marker.SECRET',
  REBORN: 'marker.REBORN',
  WINDFURY: 'marker.WINDFURY',
  DISCOVER: 'marker.DISCOVER',
  OVERLOAD: 'marker.OVERLOAD',
  COMBO: 'marker.COMBO',
  OUTCAST: 'marker.OUTCAST',
  FORGE: 'marker.FORGE',
  TRADEABLE: 'marker.TRADEABLE',
  TITAN: 'marker.TITAN',
};

export interface PossibleCardLite {
  cardId: string;
  name: string;
  cost: number;
}

export function mechanicMarkers(mechanics?: readonly string[], max = 3): TrackedMechanic[] {
  if (!mechanics?.length) return [];
  const have = new Set(mechanics.map((m) => m.toUpperCase()));
  const out: TrackedMechanic[] = [];
  for (const m of TRACKED_MECHANICS) {
    if (!have.has(m)) continue;
    out.push(m);
    if (out.length >= max) break;
  }
  return out;
}

/**
 * 未知生成牌的机制：只保留池里每张牌都有的关键词。
 * 并集会把发现/礼品大池误标成嘲讽+亡语。
 */
export function mechanicMarkersFromPool(
  mechanicsList: readonly (readonly string[] | undefined)[],
  max = 3,
): TrackedMechanic[] {
  if (!mechanicsList.length) return [];
  const sets = mechanicsList.map(
    (mechanics) => new Set((mechanics ?? []).map((m) => m.toUpperCase())),
  );
  const out: TrackedMechanic[] = [];
  for (const m of TRACKED_MECHANICS) {
    if (!sets.every((s) => s.has(m))) continue;
    out.push(m);
    if (out.length >= max) break;
  }
  return out;
}

/** 身份已知时行上不写「可能 N」，悬停仍可用 possibleJson。 */
export function showPossibleCount(knownCardId: string | undefined, poolLen: number): boolean {
  return !knownCardId && poolLen > 0;
}

export function isTrackedMechanic(id: string): id is TrackedMechanic {
  return TRACKED_SET.has(id);
}

const SKIP_TYPES = new Set(['ENCHANTMENT', 'HERO', 'HERO_POWER', 'GAME', 'PLAYER']);

function cardIdRank(id: string): number {
  if (/^CORE_/i.test(id)) return 0;
  if (/^VAN_/i.test(id)) return 2;
  return 1;
}

export function clipPossibleCards<
  T extends { id: string; name: string; cost: number; type?: string },
>(cards: readonly T[], max = POSSIBLE_POOL_MAX): PossibleCardLite[] {
  const byName = new Map<string, PossibleCardLite>();
  for (const c of cards) {
    if (!c.id || !c.name || (c.type && SKIP_TYPES.has(c.type))) continue;
    const prev = byName.get(c.name);
    if (!prev || cardIdRank(c.id) < cardIdRank(prev.cardId)) {
      byName.set(c.name, { cardId: c.id, name: c.name, cost: c.cost });
    }
  }
  const out = [...byName.values()].sort(
    (a, b) => a.cost - b.cost || compareCardName(a.name, b.name) || compareKey(a.cardId, b.cardId),
  );
  return out.slice(0, max);
}

function stripCoreVan(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '');
}

/** 只有一张且就是已知身份（含 CORE_/VAN_ 复刻）时不算「可能牌池」 */
export function possiblePoolWorthShowing(
  pool: readonly PossibleCardLite[],
  knownCardId?: string,
): boolean {
  if (pool.length === 0) return false;
  if (pool.length === 1 && knownCardId) {
    return stripCoreVan(pool[0]!.cardId) !== stripCoreVan(knownCardId);
  }
  return true;
}
