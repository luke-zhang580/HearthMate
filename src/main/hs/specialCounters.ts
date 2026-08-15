/**
 * 声明式专用计数器：id → Auto/Always/Never（双方独立）。
 * Auto：职业/已观测数值，外加已核实协同卡白名单（卡组或已打出）。
 * 玩家标签名来自 HearthSim GameTag（CORPSES / CORPSES_SPENT_THIS_GAME /
 * CURRENT_EXCAVATE_TIER / MAXRESOURCES），不编造。
 */

import { stripSetPrefix } from './poolRules';

export type CounterVis = 'auto' | 'always' | 'never';
export type CounterSide = 'mine' | 'opp';

export type SpecialCounterId =
  | 'fatigue'
  | 'died'
  | 'drawn'
  | 'played'
  | 'atk'
  | 'schools'
  | 'corpses'
  | 'corpsesSpent'
  | 'excavate'
  | 'dragons'
  | 'maxResources';

export const SPECIAL_COUNTER_IDS: readonly SpecialCounterId[] = [
  'fatigue',
  'died',
  'drawn',
  'played',
  'atk',
  'schools',
  'corpses',
  'corpsesSpent',
  'excavate',
  'dragons',
  'maxResources',
] as const;

export type CounterSideModes = { mine: CounterVis; opp: CounterVis };
export type CounterModes = Record<SpecialCounterId, CounterSideModes>;

const VIS: ReadonlySet<string> = new Set(['auto', 'always', 'never']);

export function defaultCounterModes(): CounterModes {
  const modes = {} as CounterModes;
  for (const id of SPECIAL_COUNTER_IDS) {
    modes[id] = { mine: 'auto', opp: 'auto' };
  }
  return modes;
}

export function isSpecialCounterId(id: string): id is SpecialCounterId {
  return (SPECIAL_COUNTER_IDS as readonly string[]).includes(id);
}

export function sanitizeCounterModes(raw: unknown): CounterModes | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return undefined;
  const src = raw as Record<string, unknown>;
  const out = defaultCounterModes();
  for (const id of SPECIAL_COUNTER_IDS) {
    const row = src[id];
    if (!row || typeof row !== 'object' || Array.isArray(row)) continue;
    const rec = row as Record<string, unknown>;
    if (VIS.has(String(rec.mine))) out[id].mine = rec.mine as CounterVis;
    if (VIS.has(String(rec.opp))) out[id].opp = rec.opp as CounterVis;
  }
  return out;
}

export function shouldShowCounter(mode: CounterVis | undefined, auto: boolean): boolean {
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return auto;
}

/** 龙打出计数：Firestone 同源核实卡（HSJSON 2026-08） */
export const DRAGON_COUNTER_CARDS: ReadonlySet<string> = new Set([
  'ONY_005', // Kazakusan：本局打出 4 条其他龙
  'TOY_385', // Timewinder Zarimi：本局打出 8 条其他龙
]);

/**
 * 挖掘层级计数：卡文含 Excavate a treasure / you've Excavated / you Excavate。
 * 不含仅名字撞车的 Excavated Evil（LOE_111）与 Dredge 的 Excavation Specialist（TSC_911）。
 */
export const EXCAVATE_COUNTER_CARDS: ReadonlySet<string> = new Set([
  'WW_001', // Kobold Miner
  'WW_002', // Burrow Buster
  'WW_009', // Cryopreservation
  'WW_322', // Skeleton Crew
  'WW_324', // Pile of Bones
  'WW_334', // Reinforced Plating
  'WW_349', // Badlands Brawler
  'WW_352', // Reap What You Sow
  'WW_356', // Harrowing Ox
  'WW_375', // Slagmaw the Slumbering
  'WW_378', // Smokestack
  'WW_380', // Blast Charge
  'WW_412', // Bloodrock Co. Shovel
  'WW_413', // Antique Flinger
  'WW_417', // Drilly the Kid
  'WW_426', // Blastmage Miner
  'WW_432', // Reliquary Researcher
  'WW_437', // Tram Conductor Gerry
  'WW_442', // Mo'arg Drillfist
  'DEEP_007', // Sir Finley, the Intrepid
  'DEEP_009', // Digging Straight Down
  'DEEP_018', // Shroomscavate
  'DEEP_033', // Fossilized Kaleidosaur
]);

/**
 * 尸体计数协同：非死亡骑士职业也会消耗尸体的已核实卡。
 * DK 本体走职业 Auto，不把整套 DK 卡再抄进白名单。
 */
export const CORPSE_COUNTER_CARDS: ReadonlySet<string> = new Set([
  'END_005', // Bygone Echoes：Outcast，消耗 4 尸体
]);

/**
 * 学派计数协同：卡文含 spell school(s) you've cast this game / haven't cast this game。
 * ID 经 HSJSON 2026-08 核实。
 */
export const SCHOOL_COUNTER_CARDS: ReadonlySet<string> = new Set([
  'AV_200', // Magister Dawngrasp
  'DED_524', // Multicaster
  'TSC_648', // Coral Keeper
  'TTN_071', // Sif
  'TTN_085', // Wisdom of Norgannon
  'TTN_476', // Discovery of Magic
  'TTN_478', // Inquisitive Creation
  'TTN_480', // Elemental Inspiration
  'VAC_301', // Razzle-Dazzler
  'VAC_308', // Siren Song
  'VAC_449', // Carress, Cabaret Star
]);

export function idsTouchCounter(cardIds: Iterable<string>, table: ReadonlySet<string>): boolean {
  for (const id of cardIds) {
    if (table.has(stripSetPrefix(id))) return true;
  }
  return false;
}

/** 日志玩家实体上的计数器标签 → 内部字段 */
export const PLAYER_COUNTER_TAGS: Record<string, 'corpses' | 'corpsesSpent' | 'excavate' | 'maxResources'> = {
  CORPSES: 'corpses',
  CORPSES_SPENT_THIS_GAME: 'corpsesSpent',
  CURRENT_EXCAVATE_TIER: 'excavate',
  MAXRESOURCES: 'maxResources',
};
