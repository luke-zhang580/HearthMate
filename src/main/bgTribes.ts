/**
 * 战棋可用种族：日志 BACON_SUBSET_* 与内存 TAG_RACE 整型的白名单映射。
 * 未命中白名单一律丢弃（fail-close），不把未知枚举当部落展示。
 */

/** 酒馆战棋当前会轮换的随从种族（HearthstoneJSON races 字符串） */
export const BG_TRIBE_RACES = [
  'BEAST',
  'DEMON',
  'DRAGON',
  'ELEMENTAL',
  'MECH',
  'MURLOC',
  'NAGA',
  'PIRATE',
  'QUILBOAR',
  'UNDEAD',
] as const;

export type BgTribeRace = (typeof BG_TRIBE_RACES)[number];

const TRIBE_SET = new Set<string>(BG_TRIBE_RACES);

/** HearthSim TAG_RACE → 战棋部落。只收录会进酒馆的种族。 */
const TAG_RACE_INT: Record<number, BgTribeRace> = {
  11: 'UNDEAD',
  14: 'MURLOC',
  15: 'DEMON',
  17: 'MECH',
  18: 'ELEMENTAL',
  20: 'BEAST',
  23: 'PIRATE',
  24: 'DRAGON',
  43: 'QUILBOAR',
  92: 'NAGA',
};

const SUBSET_ALIAS: Record<string, BgTribeRace> = {
  BEAST: 'BEAST',
  PET: 'BEAST',
  DEMON: 'DEMON',
  DRAGON: 'DRAGON',
  ELEMENTAL: 'ELEMENTAL',
  MECH: 'MECH',
  MECHANICAL: 'MECH',
  MURLOC: 'MURLOC',
  NAGA: 'NAGA',
  PIRATE: 'PIRATE',
  QUILBOAR: 'QUILBOAR',
  UNDEAD: 'UNDEAD',
};

export function isBgTribeRace(raw: string | undefined | null): raw is BgTribeRace {
  return !!raw && TRIBE_SET.has(raw);
}

/** BACON_SUBSET_MURLOC / BACON_SUBSET_MECHANICAL → MURLOC / MECH；其它 null */
export function raceFromBaconSubsetTag(tag: string): BgTribeRace | null {
  const m = /^BACON_SUBSET_([A-Z][A-Z0-9]*)$/i.exec(tag.trim());
  if (!m) return null;
  const key = m[1]!.toUpperCase();
  return SUBSET_ALIAS[key] ?? null;
}

export function raceFromTagRaceInt(n: number): BgTribeRace | null {
  if (!Number.isInteger(n)) return null;
  return TAG_RACE_INT[n] ?? null;
}

export function applyBaconSubsetTag(
  set: Set<string>,
  tag: string,
  value: number,
): boolean {
  const race = raceFromBaconSubsetTag(tag);
  if (!race) return false;
  if (value > 0) set.add(race);
  else set.delete(race);
  return true;
}

export function parseMemRaceInts(raw: unknown): BgTribeRace[] {
  if (!Array.isArray(raw)) return [];
  const out: BgTribeRace[] = [];
  const seen = new Set<string>();
  for (const item of raw) {
    const n = typeof item === 'number' ? item : typeof item === 'string' ? Number(item) : NaN;
    const race = raceFromTagRaceInt(n);
    if (!race || seen.has(race)) continue;
    seen.add(race);
    out.push(race);
    if (out.length >= 8) break;
  }
  return out.sort((a, b) => a.localeCompare(b));
}

/**
 * 展示用部落条：权威 availableRaces 优先；否则退回已见随从推导。
 * ALL 不展示（那是「全种族」标记，不是一条部落）。
 */
export function tribesForDisplay(
  available: readonly string[] | undefined,
  seen: readonly string[] | undefined,
): { races: string[]; approx: boolean } {
  const fromAvailable = (available ?? []).filter(isBgTribeRace);
  if (fromAvailable.length) {
    return { races: [...fromAvailable].sort((a, b) => a.localeCompare(b)), approx: false };
  }
  const fromSeen = (seen ?? []).filter(isBgTribeRace);
  return { races: [...fromSeen].sort((a, b) => a.localeCompare(b)), approx: fromSeen.length > 0 };
}
