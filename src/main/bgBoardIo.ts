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
import {
  BG_BOARD_EXPORT_VERSION,
  MAX_BG_BOARD_JSON_CHARS,
  bgBoardJsonBoards,
  bgBoardMinionToJson,
  type BgBoardJsonFailure,
} from '../shared/bgView.js';
import type { BgBoardCardVM, BgVM, MatchBgCombat, MatchBgCombatMinion } from './types';

// B8：格式版本与长度上限的单源在 shared/bgView（悬浮层导入导出共用同一套定义）
export { BG_BOARD_EXPORT_VERSION, MAX_BG_BOARD_JSON_CHARS };

export type BgBoardExportMinion = MatchBgCombatMinion;
export type BgBoardExport = MatchBgCombat & { v: number };

/** 解析失败原因（B-24）：超长不再先截断再假装「解析失败」，各原因分开报告 */
export type BgBoardParseFailure = BgBoardJsonFailure;
export type BgBoardParseResult =
  { ok: true; value: BgBoardExport } | { ok: false; reason: BgBoardParseFailure };

/** 盘面卡 / 模拟器随从 → 导出行（B8：字段映射单源在 shared/bgView） */
const compactMinion = bgBoardMinionToJson;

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
    ...(c.enchantScriptNums?.length === c.enchantCardIds?.length && c.enchantScriptNums?.length
      ? { enchantScriptNums: c.enchantScriptNums.slice() }
      : {}),
    ...(c.enchantScriptNums2?.length === c.enchantCardIds?.length && c.enchantScriptNums2?.length
      ? { enchantScriptNums2: c.enchantScriptNums2.slice() }
      : {}),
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
  // B8：文本 → 结构的那一层与悬浮层共用（shared/bgView），这里只在其上再叠主进程的
  // sanitize（引擎载荷校验）。两边各写一份解析正是「两套盘面 JSON 并存」的来源。
  const shape = bgBoardJsonBoards(raw);
  if (!shape.ok) return { ok: false, reason: shape.reason };
  const obj = shape.obj;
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
