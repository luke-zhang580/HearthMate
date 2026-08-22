/**
 * 战棋盘面 JSON 导出/导入：把上次战斗双方阵容编成可粘贴文本，再喂给 simulate-bg-battle。
 * 入参一律重建；非法字段丢弃（fail-close），不把垃圾 JSON 送进模拟器。
 */
import { pickOppCombatBoard } from './overlayCounters';
import { sanitizeSimBoard, sanitizeSimHeroId, sanitizeSimPositiveInt } from './bgSimSanitize';
import type { BgBoardCardVM, BgVM, MatchBgCombat, MatchBgCombatMinion } from './types';

export const BG_BOARD_EXPORT_VERSION = 1;
export const MAX_BG_BOARD_JSON_CHARS = 32_000;

export type BgBoardExportMinion = MatchBgCombatMinion;
export type BgBoardExport = MatchBgCombat & { v: number };

function compactMinion(c: {
  cardId: string;
  name?: string;
  atk?: number;
  health?: number;
  cost?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  techLevel?: number;
  cleave?: boolean;
  megaWindfury?: boolean;
}): BgBoardExportMinion {
  const out: BgBoardExportMinion = {
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
  };
  if (c.name) out.name = c.name;
  if (c.cost != null) out.cost = c.cost;
  if (c.taunt) out.taunt = true;
  if (c.divineShield) out.divineShield = true;
  if (c.poisonous) out.poisonous = true;
  if (c.venomous) out.venomous = true;
  if (c.windfury) out.windfury = true;
  if (c.reborn) out.reborn = true;
  if (c.techLevel != null) out.techLevel = c.techLevel;
  if (c.cleave) out.cleave = true;
  if (c.megaWindfury) out.megaWindfury = true;
  return out;
}

export function boardCardsToExport(cards: readonly BgBoardCardVM[]): BgBoardExportMinion[] {
  return cards.map((c) => compactMinion(c));
}

export function exportMinionsToBoardCards(rows: readonly BgBoardExportMinion[]): BgBoardCardVM[] {
  return rows.map((c) => ({
    cardId: c.cardId,
    name: c.name || c.cardId,
    cost: c.cost ?? 0,
    atk: c.atk,
    health: c.health,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
  }));
}

export function snapshotBgBoardExport(bg: BgVM): BgBoardExport | null {
  const mine: readonly BgBoardCardVM[] = bg.myCombatBoard?.cards ?? [];
  const opp = pickOppCombatBoard<BgBoardCardVM, BgVM['heroes'][number]>(bg.heroes);
  if (!mine.length && !opp?.cards.length) return null;
  const me = bg.heroes.find((h) => h.isMine);
  const opponent =
    bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
  const out: BgBoardExport = {
    v: BG_BOARD_EXPORT_VERSION,
    mine: boardCardsToExport(mine),
    opp: boardCardsToExport(opp?.cards ?? []),
  };
  if (me?.heroCardId) out.myHero = me.heroCardId;
  if (opponent?.heroCardId) out.oppHero = opponent.heroCardId;
  const myTier = bg.simTiers?.mine ?? me?.techLevel;
  const oppTier = bg.simTiers?.opp ?? opponent?.techLevel;
  if (myTier && myTier > 0) out.myTier = myTier;
  if (oppTier && oppTier > 0) out.oppTier = oppTier;
  return out;
}

export function serializeBgBoardExport(payload: BgBoardExport): string {
  return `${JSON.stringify(payload)}\n`;
}

function sanitizeExportBoard(raw: unknown): BgBoardExportMinion[] {
  const sim = sanitizeSimBoard(raw);
  const names = new Map<string, string>();
  if (Array.isArray(raw)) {
    for (const item of raw) {
      if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
      const row = item as Record<string, unknown>;
      if (typeof row.cardId === 'string' && typeof row.name === 'string' && row.name.trim()) {
        names.set(row.cardId, row.name.slice(0, 200));
      }
    }
  }
  return sim.map((m) => compactMinion({ ...m, name: names.get(m.cardId) }));
}

/** 字符串或对象；结构不对 / 双方都空盘 → null */
export function parseBgBoardExport(raw: unknown): BgBoardExport | null {
  let src: unknown = raw;
  if (typeof raw === 'string') {
    const t = raw.trim().slice(0, MAX_BG_BOARD_JSON_CHARS);
    if (!t || t[0] !== '{') return null;
    try {
      src = JSON.parse(t) as unknown;
    } catch {
      return null;
    }
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return null;
  const obj = src as Record<string, unknown>;
  const mine = sanitizeExportBoard(obj.mine);
  const opp = sanitizeExportBoard(obj.opp);
  if (!mine.length && !opp.length) return null;
  const out: BgBoardExport = { v: BG_BOARD_EXPORT_VERSION, mine, opp };
  const myHero = sanitizeSimHeroId(obj.myHero);
  const oppHero = sanitizeSimHeroId(obj.oppHero);
  if (myHero) out.myHero = myHero;
  if (oppHero) out.oppHero = oppHero;
  const myTier = sanitizeSimPositiveInt(obj.myTier, 7);
  const oppTier = sanitizeSimPositiveInt(obj.oppTier, 7);
  if (myTier) out.myTier = myTier;
  if (oppTier) out.oppTier = oppTier;
  return out;
}

export function matchBgCombatFromExport(payload: BgBoardExport): {
  mine: BgBoardCardVM[];
  opp: BgBoardCardVM[];
  myHero?: string;
  oppHero?: string;
  myTier?: number;
  oppTier?: number;
} {
  return {
    mine: exportMinionsToBoardCards(payload.mine),
    opp: exportMinionsToBoardCards(payload.opp),
    ...(payload.myHero ? { myHero: payload.myHero } : {}),
    ...(payload.oppHero ? { oppHero: payload.oppHero } : {}),
    ...(payload.myTier ? { myTier: payload.myTier } : {}),
    ...(payload.oppTier ? { oppTier: payload.oppTier } : {}),
  };
}
