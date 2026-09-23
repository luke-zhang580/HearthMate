/**
 * 战棋可用种族：日志 BACON_SUBSET_* 与内存 TAG_RACE 整型的白名单映射。
 * 未命中白名单一律丢弃（fail-close），不把未知枚举当部落展示。
 */

/** 酒馆战棋当前会轮换的随从种族（HearthstoneJSON races 字符串） */
export const BG_TRIBE_RACES = [
  'ABERRATION',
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

type BgTribeRace = (typeof BG_TRIBE_RACES)[number];

/**
 * 白名单里尚无 TAG_RACE 整型的部落。B4-15 / B3-17：@firestone-hs/reference-data 3.0.211 起
 * `Race.ABERRATION = 126`（HearthDb 同值），畸变已补进 BG_TAG_RACE_INT，此表为空；
 * bgTribes.test 仍会在新部落出现整型时提醒补表。
 */
export const BG_TRIBES_WITHOUT_RACE_INT: readonly BgTribeRace[] = [];

const TRIBE_SET = new Set<string>(BG_TRIBE_RACES);

/**
 * HearthSim TAG_RACE → 战棋部落。只收录会进酒馆的种族。
 * 手写值必须与 @firestone-hs/reference-data 的 `Race` 枚举逐值一致
 * （bgTribes.test 有自动断言，B-17）；改这里先看那份测试。
 */
export const BG_TAG_RACE_INT: Readonly<Record<number, BgTribeRace>> = {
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
  126: 'ABERRATION',
};

const SUBSET_ALIAS: Record<string, BgTribeRace> = {
  ABERRATION: 'ABERRATION',
  BEAST: 'BEAST',
  PET: 'BEAST',
  DEMON: 'DEMON',
  DRAGON: 'DRAGON',
  ELEMENTAL: 'ELEMENTAL',
  // B3-07：HearthDb 的真实标签名
  ELEMENTALS: 'ELEMENTAL',
  MECH: 'MECH',
  MECHANICAL: 'MECH',
  MURLOC: 'MURLOC',
  NAGA: 'NAGA',
  PIRATE: 'PIRATE',
  QUILBOAR: 'QUILBOAR',
  QUILLBOAR: 'QUILBOAR',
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
  return BG_TAG_RACE_INT[n] ?? null;
}

export function applyBaconSubsetTag(set: Set<string>, tag: string, value: number): boolean {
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
    // 上限与 MAX_VALID_TRIBES 单源（B-17）：以前写死 8，比部落总数 10 还小
    if (out.length >= MAX_VALID_TRIBES) break;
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

/**
 * Hearthstone TAG_RACE / @firestone-hs/reference-data Race 整型。
 * 与 TAG_RACE_INT 互逆：只含会进酒馆的部落。
 */
const TRIBE_TO_RACE_INT = Object.fromEntries(
  Object.entries(BG_TAG_RACE_INT).map(([n, race]) => [race, Number(n)]),
) as Record<BgTribeRace, number>;

const RACE_INT_SET = new Set(Object.keys(BG_TAG_RACE_INT).map(Number));

/** 战棋部落 Race 整型上限（= 当前会轮换的部落数）；IPC / 内存侧车防撑大 */
export const MAX_VALID_TRIBES = BG_TRIBE_RACES.length;

/** 是否为会进酒馆的 Race 整型（11=UNDEAD … 92=NAGA） */
export function isBgTribeRaceInt(n: number): boolean {
  return Number.isInteger(n) && RACE_INT_SET.has(n);
}

/**
 * BACON_SUBSET / availableRaces 字符串 → 模拟器 validTribes（Race 整型数组）。
 *
 * 空集合表示「未知」而非「无部落」：CardsData.isValidTribe 把
 * `!(validTribes?.length)` 当成全落放行，空数组与 undefined 同义；
 * 但仍不传空数组，避免调用方误读成「本局没有部落」。
 * 未识别的名字丢弃。结果按 Race 整型排序，便于测试稳定。
 */
export function racesToValidTribes(
  races: Iterable<string> | null | undefined,
): number[] | undefined {
  if (!races) return undefined;
  const seen = new Set<number>();
  const out: number[] = [];
  for (const raw of races) {
    if (!isBgTribeRace(raw)) continue;
    const n = TRIBE_TO_RACE_INT[raw];
    if (n == null || seen.has(n)) continue;
    seen.add(n);
    out.push(n);
    if (out.length >= MAX_VALID_TRIBES) break;
  }
  if (!out.length) return undefined;
  return out.sort((a, b) => a - b);
}
