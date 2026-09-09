import { isBattlegroundsType } from './hs/powerLog';
import { compareKey } from './collate';
import type { AppSettings, BgBoardCardVM, GameVM, MatchRecord } from './types';

export { isBattlegroundsType };

export interface DeckEntry {
  dbfId: number;
  initial: number;
  remaining: number;
  premium?: number;
}

export type GraveKind = 'died' | 'discarded' | 'milled';

export const NON_BOARD_OCCUPANCY_TYPES = new Set([
  'WEAPON',
  'HERO',
  'HERO_POWER',
  'SPELL',
  'ENCHANTMENT',
  'GAME',
  'PLAYER',
  'LOCATION',
]);

export interface GraveEntry {
  cardId: string;
  count: number;
  kind: GraveKind;
  diedTurns?: number[];
  lastSeq?: number;
}

export interface EffectEntry {
  entityId: number;
  cardId: string;
  controller: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
  durability?: number;
  damage?: number;
  atk?: number;
  cooldown?: number;
}

/** 日志不可完整跟踪的模式：只提示，不造假面板 */
export function unsupportedGameMode(gt?: string): 'mercenaries' | undefined {
  return gt?.startsWith('GT_MERCENARIES') ? 'mercenaries' : undefined;
}

export interface BgBoardSnap {
  turn: number;
  cards: BgBoardCardVM[];
}

export interface BgMinionCombat {
  atk: number;
  health: number;
  damage: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  windfuryOwn?: boolean;
  reborn?: boolean;
  cleave?: boolean;
  megaWindfury?: boolean;
}

export interface BgHeroEntry {
  entityId: number;
  playerId: number;
  heroCardId: string;
  health: number;
  healthKnown?: boolean;
  armor: number;
  damage: number;
  techLevel?: number;
  place?: number;
  isNextOpponent?: boolean;
  lastBoard?: BgBoardCardVM[];
  boards?: BgBoardSnap[];
  trinkets?: { entityId: number; cardId: string }[];
  tierUps?: { tier: number; turn: number }[];
}

export const BG_BOARDS_MAX = 6;

const UNRECORDED_GAME_TYPES = new Set(['GT_VS_AI', 'GT_TUTORIAL']);

export function isUnrecordedGameType(gameType?: string): boolean {
  if (!gameType) return false;
  return (
    UNRECORDED_GAME_TYPES.has(gameType) ||
    gameType.endsWith('_AI') ||
    gameType.includes('_VS_AI') ||
    gameType.includes('_AI_VS_')
  );
}

export function bgTagEffectiveHealth(
  health: number,
  damage: number,
  armor: number,
  healthKnown = true,
): number | undefined {
  if (!healthKnown || health <= 0) return undefined;
  const effective = health - damage + armor;
  return effective > 0 ? effective : undefined;
}

export function shouldPersistMatch(
  m: Pick<MatchRecord, 'gameType'>,
  s: Pick<AppSettings, 'recordFriendlyMatches'>,
): boolean {
  return m.gameType !== 'GT_VS_FRIEND' || !!s.recordFriendlyMatches;
}

export function powerCatchupFinal(catchupFinal?: boolean): boolean {
  return catchupFinal ?? true;
}

export const GRAVE_KIND_ORDER: Record<GraveKind, number> = { died: 0, discarded: 1, milled: 2 };
export const EFFECT_KIND_ORDER: Record<EffectEntry['kind'], number> = {
  weapon: 0,
  quest: 1,
  location: 2,
};
export const QUEST_MECHANICS = new Set(['QUEST', 'QUESTLINE', 'SIDEQUEST']);

export function isBgAnomalyCard(card: { type?: string } | undefined, cardId: string): boolean {
  if (!cardId) return false;
  if (card?.type === 'BATTLEGROUND_ANOMALY') return true;
  if (card?.type) return false;
  return /^(?:BG\d+|BGDUO)_Anomaly_\d+$/i.test(cardId);
}

export function isBgTrinketCard(card: { type?: string } | undefined, cardId: string): boolean {
  if (!cardId) return false;
  if (card?.type === 'BATTLEGROUND_TRINKET') return true;
  if (card?.type) return false;
  return /_(?:MagicItem|Trinket)_/i.test(cardId);
}

export function emptyGame(inGame: boolean): GameVM {
  return { inGame, turn: 0, myTurn: false, myThinkSec: 0, oppThinkSec: 0 };
}

export function schoolsToList(m: Map<string, number>): { school: string; count: number }[] {
  return [...m.entries()]
    .map(([school, count]) => ({ school, count }))
    .sort((a, b) => compareKey(a.school, b.school));
}

export const MAX_PENDING = 4000;
