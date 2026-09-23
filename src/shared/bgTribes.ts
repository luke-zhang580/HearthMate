/**
 * 战棋可用种族的渲染层部分：部落白名单 + 部落条（tribesForDisplay）。
 * 日志 BACON_SUBSET_* 与内存 TAG_RACE 整型的映射只在 Rust `hm-core::bg::tribes`（生产唯一一份）；
 * 这里原有的一整份映射副本不进生产、只被单测护着，2026-09-23 C2-15 删除，
 * 整型与 reference-data 的逐值对拍改为 bgTribes.test 直接读 Rust 源码。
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

const TRIBE_SET = new Set<string>(BG_TRIBE_RACES);

export function isBgTribeRace(raw: string | undefined | null): raw is BgTribeRace {
  return !!raw && TRIBE_SET.has(raw);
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
