/**
 * 对手手牌特殊池与附魔：Firestone 具名组 + ATTACHED 附魔。
 * 只认解包 groups 白名单，不猜卡名。
 */
import { cardIdLookupKeys } from '../firestonePack';
import { compareCardName } from '../collate';
import { stripSetPrefix } from './poolRules';

export const SPECIAL_HAND_POOLS = [
  'CONCOCTIONS',
  'DARK_GIFTS',
  'ANIMAL_COMPANION_TOKENS',
  'LACKEY_TOKENS',
  'DREAM_CARDS',
  'SPARE_PARTS',
  'SILVER_HAND_RECRUIT_TOKEN_IDS_ALL',
  'ADVENTURER_TOKENS',
  'TOTEMS',
  'WILDSEEDS',
  'DREADSEEDS',
  'PLAGUES',
  'CREWMATES',
] as const;

export type SpecialHandPool = (typeof SPECIAL_HAND_POOLS)[number];

const POOL_SET: ReadonlySet<string> = new Set(SPECIAL_HAND_POOLS);

export function isSpecialHandPool(name: string): name is SpecialHandPool {
  return POOL_SET.has(name);
}

export function groupIdSet(ids: readonly string[] | undefined): Set<string> {
  const out = new Set<string>();
  for (const id of ids ?? []) {
    for (const key of cardIdLookupKeys(id)) out.add(key);
  }
  return out;
}

/** 池内每一张都在组里才算；缺一张就不标，避免大发现池误撞。 */
export function poolMatchesGroup(ids: readonly string[], group: ReadonlySet<string>): boolean {
  if (ids.length === 0 || group.size === 0) return false;
  for (const id of ids) {
    if (!cardIdLookupKeys(id).some((key) => group.has(key) || group.has(stripSetPrefix(key)))) {
      return false;
    }
  }
  return true;
}

export function specialPoolKeyOf(
  ids: readonly string[],
  groups: Record<string, string[]> | undefined,
): SpecialHandPool | undefined {
  if (!ids.length || !groups) return undefined;
  for (const name of SPECIAL_HAND_POOLS) {
    const set = groupIdSet(groups[name]);
    if (poolMatchesGroup(ids, set)) return name;
  }
  return undefined;
}

export interface HandEnchantState {
  enchParent: Map<number, number>;
  enchCards: Map<number, string>;
  buffs: Map<number, Map<number, string>>;
}

function putBuff(state: HandEnchantState, parentId: number, enchId: number, cardId: string): void {
  let m = state.buffs.get(parentId);
  if (!m) {
    m = new Map();
    state.buffs.set(parentId, m);
  }
  m.set(enchId, cardId);
}

export function applyHandAttach(
  state: HandEnchantState,
  opts: {
    enchId: number;
    parentId: number;
    cardId?: string;
    parentInOppHand: boolean;
  },
): void {
  const prev = state.enchParent.get(opts.enchId);
  if (prev != null && prev !== opts.parentId) {
    state.buffs.get(prev)?.delete(opts.enchId);
  }
  if (opts.parentId <= 0) {
    state.enchParent.delete(opts.enchId);
    state.enchCards.delete(opts.enchId);
    if (prev != null) state.buffs.get(prev)?.delete(opts.enchId);
    return;
  }
  state.enchParent.set(opts.enchId, opts.parentId);
  if (opts.cardId) state.enchCards.set(opts.enchId, opts.cardId);
  else state.enchCards.delete(opts.enchId);
  // 父卡尚未进手时只记附魔关系，进手后再 adopt；避免把场面附魔塞进手牌表。
  if (!opts.parentInOppHand || !opts.cardId) return;
  putBuff(state, opts.parentId, opts.enchId, opts.cardId);
}

/** 手牌入手后，把已记录的 ATTACHED 收成可见 buff。 */
export function adoptHandBuffs(state: HandEnchantState, parentId: number): void {
  for (const [enchId, parent] of state.enchParent) {
    if (parent !== parentId) continue;
    const cardId = state.enchCards.get(enchId);
    if (!cardId) continue;
    putBuff(state, parentId, enchId, cardId);
  }
}

export function detachEnchant(state: HandEnchantState, enchId: number): void {
  const parent = state.enchParent.get(enchId);
  state.enchParent.delete(enchId);
  state.enchCards.delete(enchId);
  if (parent != null) state.buffs.get(parent)?.delete(enchId);
}

export function clearHandBuffs(
  state: { buffs: Map<number, Map<number, string>> },
  parentId: number,
): void {
  state.buffs.delete(parentId);
}

export function handBuffVMs(
  buffs: Map<number, string> | undefined,
  nameOf: (id: string) => string,
): { cardId: string; name: string }[] {
  if (!buffs?.size) return [];
  const out: { cardId: string; name: string }[] = [];
  for (const cardId of buffs.values()) {
    if (!cardId) continue;
    out.push({ cardId, name: nameOf(cardId) });
  }
  out.sort((a, b) => compareCardName(a.name, b.name) || a.cardId.localeCompare(b.cardId));
  return out.slice(0, 8);
}
