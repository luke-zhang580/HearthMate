/**
 * 战棋盘面 JSON 导出/导入：把上次战斗双方阵容编成可粘贴文本，再喂给 simulate-bg-battle。
 * 入参一律重建；非法字段丢弃（fail-close），不把垃圾 JSON 送进模拟器。
 *
 * 格式版本（B-10）：
 * - v1：双方随从（基础身材 + 关键词）、英雄、等级。
 * - v2：随从追加 enchantCardIds（磁力 / 临时亡语等，pro 引擎 enchantments 的来源）；
 *   顶层追加 myHealth / oppHealth（有效生命）、anomaly（本局异常 cardId）、
 *   availableRaces（本局可用部落）。缺这些字段的 v1 文本照常读取（向后兼容），
 *   但导入后的模拟精度低于 v2——v1 丢了附魔仍会被标 engine:'pro'。
 */
import { pickOppCombatBoard } from '../shared/overlay.js';
import {
  sanitizeSimAnomalies,
  sanitizeSimBoard,
  sanitizeSimHealth,
  sanitizeSimHeroId,
  sanitizeSimPositiveInt,
} from './bgSimSanitize';
import { isBgTribeRace } from '../shared/bgTribes.js';
import type { BgBoardCardVM, BgVM, MatchBgCombat, MatchBgCombatMinion } from './types';

export const BG_BOARD_EXPORT_VERSION = 2;
export const MAX_BG_BOARD_JSON_CHARS = 32_000;

export type BgBoardExportMinion = MatchBgCombatMinion;
export type BgBoardExport = MatchBgCombat & { v: number };

/** 解析失败原因（B-24）：超长不再先截断再假装「解析失败」，各原因分开报告 */
export type BgBoardParseFailure = 'empty' | 'too-long' | 'not-json' | 'shape' | 'no-minions';
export type BgBoardParseResult =
  { ok: true; value: BgBoardExport } | { ok: false; reason: BgBoardParseFailure };

/** 盘面卡 / 模拟器随从 → 导出行：只写有值的字段 */
function compactMinion(c: Partial<BgBoardExportMinion> & { cardId: string }): BgBoardExportMinion {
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
  if (c.enchantCardIds?.length) out.enchantCardIds = c.enchantCardIds.slice();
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
    ...(c.enchantCardIds?.length ? { enchantCardIds: c.enchantCardIds.slice() } : {}),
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
  // v2：有效生命（生命 + 护甲）、异常、可用部落
  const myHealth = me ? me.health + me.armor : 0;
  const oppHealth = opponent ? opponent.health + opponent.armor : 0;
  if (myHealth > 0) out.myHealth = myHealth;
  if (oppHealth > 0) out.oppHealth = oppHealth;
  if (bg.anomaly?.cardId) out.anomaly = bg.anomaly.cardId;
  if (bg.availableRaces?.length) out.availableRaces = bg.availableRaces.slice();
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

/**
 * 字符串或对象 → 盘面；带失败原因（B-24）。
 * 超长文本直接拒绝为 'too-long'，不再 slice 后解析——截断的 JSON 必然解析失败，
 * 之前把「太长」伪装成「不是 JSON」。
 */
export function parseBgBoardExportDetailed(raw: unknown): BgBoardParseResult {
  let src: unknown = raw;
  if (typeof raw === 'string') {
    const t = raw.trim();
    if (!t) return { ok: false, reason: 'empty' };
    if (t.length > MAX_BG_BOARD_JSON_CHARS) return { ok: false, reason: 'too-long' };
    if (t[0] !== '{') return { ok: false, reason: 'not-json' };
    try {
      src = JSON.parse(t) as unknown;
    } catch {
      return { ok: false, reason: 'not-json' };
    }
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return { ok: false, reason: 'shape' };
  const obj = src as Record<string, unknown>;
  const mine = sanitizeExportBoard(obj.mine);
  const opp = sanitizeExportBoard(obj.opp);
  if (!mine.length && !opp.length) return { ok: false, reason: 'no-minions' };
  const out: BgBoardExport = { v: BG_BOARD_EXPORT_VERSION, mine, opp };
  const myHero = sanitizeSimHeroId(obj.myHero);
  const oppHero = sanitizeSimHeroId(obj.oppHero);
  if (myHero) out.myHero = myHero;
  if (oppHero) out.oppHero = oppHero;
  const myTier = sanitizeSimPositiveInt(obj.myTier, 7);
  const oppTier = sanitizeSimPositiveInt(obj.oppTier, 7);
  if (myTier) out.myTier = myTier;
  if (oppTier) out.oppTier = oppTier;
  // v2 字段：v1 文本缺省即跳过（向后兼容）
  const myHealth = sanitizeSimHealth(obj.myHealth);
  const oppHealth = sanitizeSimHealth(obj.oppHealth);
  if (myHealth) out.myHealth = myHealth;
  if (oppHealth) out.oppHealth = oppHealth;
  const anomaly = sanitizeSimAnomalies([obj.anomaly])[0];
  if (anomaly) out.anomaly = anomaly;
  if (Array.isArray(obj.availableRaces)) {
    const races = [...new Set(obj.availableRaces.filter(isBgTribeRace))].sort((a, b) =>
      a.localeCompare(b),
    );
    if (races.length) out.availableRaces = races;
  }
  return { ok: true, value: out };
}

/** 字符串或对象；结构不对 / 双方都空盘 / 超长 → null（原因见 parseBgBoardExportDetailed） */
export function parseBgBoardExport(raw: unknown): BgBoardExport | null {
  const r = parseBgBoardExportDetailed(raw);
  return r.ok ? r.value : null;
}
