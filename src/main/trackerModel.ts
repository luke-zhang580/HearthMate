import { isBattlegroundsType } from './hs/powerLog';
import { compareCardName, compareKey } from './collate';
import type { DeckKnownEntry } from './gameSession';
import type { AppSettings, BgBoardCardVM, DeckKnownCardVM, GameVM, MatchRecord } from './types';

export { isBattlegroundsType };

export interface DeckEntry {
  dbfId: number;
  initial: number;
  remaining: number;
  premium?: number;
}

export type GraveKind = 'died' | 'discarded' | 'milled';

/**
 * 我方卡组条目与 cardId→dbf 记忆化表的单写端（T-08）。
 * 不变量：条目成员变化（add / clear）必然清 byCardId；卡库变化（refreshNames）只清缓存。
 * 读端拿 `entries` 只读遍历、改 `remaining` / `premium` 不违反不变量（成员未变）。
 * 其它模块不得直接 `entries.set / clear`——散落的清点正是 T-08 的病灶。
 */
export class DeckIndex {
  private readonly map = new Map<number, DeckEntry>();
  /** cardId → 当前卡组 dbf（null = 负缓存）；成员变化时清空 */
  private readonly byCardId = new Map<string, number | null>();

  /** 只读视图（形状仍是 Map，供既有宿主接口遍历） */
  get entries(): Map<number, DeckEntry> {
    return this.map;
  }

  get size(): number {
    return this.map.size;
  }

  get(dbf: number): DeckEntry | undefined {
    return this.map.get(dbf);
  }

  has(dbf: number): boolean {
    return this.map.has(dbf);
  }

  values(): IterableIterator<DeckEntry> {
    return this.map.values();
  }

  /** 追加 count 张（同 dbf 合并） */
  add(dbf: number, count: number): void {
    const cur = this.map.get(dbf);
    if (cur) {
      cur.initial += count;
      cur.remaining += count;
    } else {
      this.map.set(dbf, { dbfId: dbf, initial: count, remaining: count });
    }
    this.byCardId.clear();
  }

  clear(): void {
    this.map.clear();
    this.byCardId.clear();
  }

  /** 卡库异步加载 / 换语言：别名可见性变了，负缓存必须作废 */
  invalidateLookup(): void {
    this.byCardId.clear();
  }

  /** 记忆化的 cardId → dbf；lookup 只在缓存缺失时执行 */
  dbfOf(cardId: string, lookup: (cardId: string) => number | null): number | null {
    if (!cardId) return null;
    const cached = this.byCardId.get(cardId);
    if (cached !== undefined) return cached;
    const found = lookup(cardId);
    this.byCardId.set(cardId, found);
    return found;
  }

  /** cardId 对应的卡组条目；不在卡组返回 undefined（读端用它替代 `get(dbf)!`） */
  entryOf(cardId: string, lookup: (cardId: string) => number | null): DeckEntry | undefined {
    const dbf = this.dbfOf(cardId, lookup);
    return dbf == null ? undefined : this.map.get(dbf);
  }

  /** 测试用：缓存条目数 */
  debugLookupSize(): number {
    return this.byCardId.size;
  }

  /** 测试用：缓存里的值（undefined = 未缓存，null = 负缓存） */
  debugLookupGet(cardId: string): number | null | undefined {
    return this.byCardId.get(cardId);
  }
}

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

/**
 * 对局中（重新）导入卡组后按本局历史近似重算 remaining——我方 / 对手共用一份口径（T-05）：
 * - 观察到实体级 DECK 事件（debited 非空）：按离库实体的原始身份逐张扣，生成牌（generated）跳过；
 * - 否则兼容旧 / 不完整追赶日志：已打出 + 被磨（milled）+ 被弃（discarded；此前从牌库抽出，
 *   须一并扣，获得牌同名弃置带来的轻微高估可接受）+ 仍在手且来自本人牌库的已知牌。
 * died 不单独扣：随从打出后阵亡已由 played 覆盖，再扣即双扣。
 * 隐藏离库挂账（pendingDeckExit）身份未知，等 reveal 到达时走正常扣减。
 * 返回走的是哪条路径，便于测试与排查。
 */
export function replayDeckHistory(
  h: {
    debited: ReadonlySet<number>;
    generated: ReadonlySet<number>;
    origins: ReadonlyMap<number, string>;
    played: ReadonlyMap<string, number>;
    grave: Iterable<GraveEntry>;
    /** 仍在手且来自本人牌库的已知牌 id（每张一项） */
    handFromDeck: Iterable<string>;
  },
  dec: (cardId: string, n: number) => void,
): 'entity' | 'fallback' {
  if (h.debited.size > 0) {
    for (const eid of h.debited) {
      if (h.generated.has(eid)) continue;
      const cardId = h.origins.get(eid);
      if (cardId) dec(cardId, 1);
    }
    return 'entity';
  }
  for (const [cardId, n] of h.played) dec(cardId, n);
  for (const g of h.grave) {
    if (g.kind === 'milled' || g.kind === 'discarded') dec(g.cardId, g.count);
  }
  for (const cardId of h.handFromDeck) dec(cardId, 1);
  return 'fallback';
}

/**
 * 备牌区剩余：按本局已打出的同名张数扣减。
 * 不扣「主卡组离库数」——那一档与打出数单位不同，会把「先抽主卡组同名、再打出备牌」算漏。
 * ETC 乐队成员不能与主卡组重复；千变机甲模块与本体也不是同一张。发现/衍生的同名复制被打出也会扣。
 */
export function sideboardRemaining(initial: number, played: number): number {
  return Math.max(0, initial - Math.max(0, played));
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

/**
 * power-lines 的 catchupFinal 归一（L-16）：所有追赶路径都显式传值，缺省只可能来自实时行
 * （catchup=false，feedPower 根本不看该参数）。默认值已去掉——合成/边角事件不会再被
 * 当成"追赶最后一批"而提前触发 finishPowerCatchup()。
 */
export function powerCatchupFinal(catchupFinal?: boolean): boolean {
  return catchupFinal === true;
}

export const GRAVE_KIND_ORDER: Record<GraveKind, number> = { died: 0, discarded: 1, milled: 2 };
export const EFFECT_KIND_ORDER: Record<EffectEntry['kind'], number> = {
  weapon: 0,
  quest: 1,
  location: 2,
};
export const QUEST_MECHANICS = new Set(['QUEST', 'QUESTLINE', 'SIDEQUEST']);

type HsSecretFace = { type?: string; rarity?: string; mechanics?: string[] };

/** HSJSON 卡面：真·奥秘必须是 SPELL + SECRET，且不能带任务机制。查不到不当奥秘。 */
export function isHsSecretCard(card: HsSecretFace | undefined): boolean {
  if (!card) return false;
  if (card.mechanics?.some((m) => QUEST_MECHANICS.has(m))) return false;
  return card.type === 'SPELL' && !!card.mechanics?.includes('SECRET');
}

/**
 * SECRET 区里的任务 / 任务线。风暴城任务线本体和阶段在 HSJSON 经常不标 QUESTLINE
 * （寻求指引 / 发现虚空碎片只有 DISCOVER 或什么都没有），但它们是传说法术且不是奥秘。
 */
export function isHsSecretZoneQuest(card: HsSecretFace | undefined): boolean {
  if (!card) return false;
  if (card.mechanics?.some((m) => QUEST_MECHANICS.has(m))) return true;
  return (
    card.type === 'SPELL' && card.rarity === 'LEGENDARY' && !card.mechanics?.includes('SECRET')
  );
}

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

/**
 * 把牌库已知牌表转成 VM（L3/L4）。位置已知的排前面（顶 → 序号 → 底），
 * 其余按费用 / 名称，保证渲染顺序稳定。
 */
export function deckKnownVMs(
  known: ReadonlyMap<number, DeckKnownEntry>,
  lookup: (cardId: string) => { name?: string; cost?: number; rarity?: string } | undefined,
): DeckKnownCardVM[] {
  const out: DeckKnownCardVM[] = [];
  for (const entry of known.values()) {
    if (!entry.cardId) continue;
    const card = lookup(entry.cardId);
    out.push({
      cardId: entry.cardId,
      name: card?.name ?? entry.cardId,
      cost: card?.cost ?? 0,
      ...(card?.rarity ? { rarity: card.rarity } : {}),
      source: entry.source,
      ...(entry.position !== undefined ? { position: entry.position } : {}),
    });
  }
  out.sort(
    (a, b) =>
      deckKnownOrder(a.position) - deckKnownOrder(b.position) ||
      a.cost - b.cost ||
      compareCardName(a.name, b.name),
  );
  return out;
}

/** 排序权重：牌库顶最前、牌库底最后，中间按原始序号 */
function deckKnownOrder(position: DeckKnownCardVM['position']): number {
  if (position === 'top') return -1;
  if (position === 'bottom') return Number.MAX_SAFE_INTEGER;
  if (typeof position === 'number') return position;
  return Number.MAX_SAFE_INTEGER - 1;
}

/** 牌库顶 / 底的已知牌（L4）：只取效果显式指定过位置的那些 */
export function knownAtDeckEdge(
  cards: readonly DeckKnownCardVM[],
  edge: 'top' | 'bottom',
): DeckKnownCardVM[] {
  return cards.filter((card) => card.position === edge);
}
