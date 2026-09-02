/**
 * 构筑视图拼装：墓地 / 场面 / 机制池徽章。
 * 不持有对局状态，由 Tracker 传入当前快照。
 */
import { compareCardName } from './collate';
import type { CardData } from './cards';
import type {
  BoardMinionVM,
  BoardVM,
  GraveCardVM,
  GravePoolBadgeVM,
  GravePoolCardVM,
  GravePoolsVM,
  GraveVM,
} from './types';
import { GRAVE_KIND_ORDER, type GraveEntry } from './trackerModel';

export function sideGraveVM(
  map: Map<string, GraveEntry>,
  getCard: (cardId: string) => CardData | undefined,
): GraveCardVM[] {
  const list: GraveCardVM[] = [];
  for (const e of map.values()) {
    const card = getCard(e.cardId);
    list.push({
      cardId: e.cardId,
      name: card?.name ?? e.cardId,
      cost: card?.cost ?? 0,
      count: e.count,
      kind: e.kind,
    });
  }
  list.sort(
    (a, b) =>
      GRAVE_KIND_ORDER[a.kind] - GRAVE_KIND_ORDER[b.kind] ||
      a.cost - b.cost ||
      compareCardName(a.name, b.name),
  );
  return list;
}

export function mechanicPoolCards(
  grave: Map<string, GraveEntry>,
  getCard: (cardId: string) => CardData | undefined,
  filter: (card: CardData) => boolean,
): CardData[] {
  const seen = new Set<string>();
  const cards: CardData[] = [];
  for (const e of grave.values()) {
    if (e.kind !== 'died') continue;
    if (seen.has(e.cardId)) continue;
    const card = getCard(e.cardId);
    if (!card || card.type !== 'MINION') continue;
    if (!filter(card)) continue;
    seen.add(e.cardId);
    cards.push(card);
  }
  cards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
  return cards;
}

export function poolBadgeOf(
  cards: CardData[],
  grave: Map<string, GraveEntry>,
  titleLimit = 5,
): GravePoolBadgeVM {
  let count = 0;
  const listed: GravePoolCardVM[] = [];
  for (const c of cards) {
    const n = grave.get(`${c.id}\0died`)?.count ?? 1;
    count += n;
    listed.push({ cardId: c.id, name: c.name, cost: c.cost, count: n });
  }
  return {
    count,
    names: cards.slice(0, titleLimit).map((c) => c.name),
    cards: listed,
  };
}

export function myPoolsVMFrom(
  grave: Map<string, GraveEntry>,
  getCard: (cardId: string) => CardData | undefined,
): GravePoolsVM | undefined {
  const resurrect = poolBadgeOf(
    mechanicPoolCards(grave, getCard, () => true),
    grave,
  );
  const deathrattle = poolBadgeOf(
    mechanicPoolCards(grave, getCard, (c) => !!c.mechanics?.includes('DEATHRATTLE')),
    grave,
  );
  const murloc = poolBadgeOf(
    mechanicPoolCards(grave, getCard, (c) => !!c.races?.includes('MURLOC')),
    grave,
  );
  if (resurrect.count === 0 && deathrattle.count === 0 && murloc.count === 0) return undefined;
  return { resurrect, deathrattle, murloc };
}

export function graveVMFrom(
  myGrave: Map<string, GraveEntry>,
  oppGrave: Map<string, GraveEntry>,
  getCard: (cardId: string) => CardData | undefined,
): GraveVM | null {
  if (myGrave.size === 0 && oppGrave.size === 0) return null;
  const pools = myPoolsVMFrom(myGrave, getCard);
  return {
    mine: sideGraveVM(myGrave, getCard),
    opp: sideGraveVM(oppGrave, getCard),
    ...(pools ? { pools } : {}),
  };
}

export type BoardCombatSnap = {
  atk?: number;
  health?: number;
  damage?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  reborn?: boolean;
  windfury?: boolean;
  stealth?: boolean;
  frozen?: boolean;
  dormant?: boolean;
  lifesteal?: boolean;
  silenced?: boolean;
  immune?: boolean;
  cantAttack?: boolean;
  titanUsed?: number;
};

export function boardVMFrom(
  bgMode: boolean,
  minionsInPlay: Map<number, { controller: number; cardId: string; seq: number }>,
  myPlayerId: number,
  getCard: (cardId: string) => CardData | undefined,
  combatOf?: (entityId: number) => BoardCombatSnap | undefined,
): BoardVM | null {
  if (bgMode) return null;
  if (minionsInPlay.size === 0) return null;
  const mine: BoardMinionVM[] = [];
  const opp: BoardMinionVM[] = [];
  for (const [entityId, m] of minionsInPlay) {
    const card = getCard(m.cardId);
    const combat = combatOf?.(entityId);
    const hp =
      combat?.health != null
        ? Math.max(0, Math.floor(combat.health) - Math.floor(combat.damage ?? 0))
        : undefined;
    const vm: BoardMinionVM = {
      entityId,
      cardId: m.cardId,
      name: card?.name ?? m.cardId,
      cost: card?.cost ?? 0,
      playIndex: m.seq,
      ...(combat?.atk != null ? { atk: combat.atk } : {}),
      ...(hp != null ? { health: hp } : {}),
      ...(combat?.taunt ? { taunt: true } : {}),
      ...(combat?.divineShield ? { divineShield: true } : {}),
      ...(combat?.poisonous ? { poisonous: true } : {}),
      ...(combat?.reborn ? { reborn: true } : {}),
      ...(combat?.windfury ? { windfury: true } : {}),
      ...(combat?.stealth ? { stealth: true } : {}),
      ...(combat?.frozen ? { frozen: true } : {}),
      ...(combat?.dormant ? { dormant: true } : {}),
      ...(combat?.lifesteal ? { lifesteal: true } : {}),
      ...(combat?.silenced ? { silenced: true } : {}),
      ...(combat?.immune ? { immune: true } : {}),
      ...(combat?.cantAttack ? { cantAttack: true } : {}),
      ...(combat?.titanUsed != null ? { titanUsed: combat.titanUsed } : {}),
    };
    if (m.controller === myPlayerId) mine.push(vm);
    else opp.push(vm);
  }
  mine.sort((a, b) => a.playIndex - b.playIndex);
  opp.sort((a, b) => a.playIndex - b.playIndex);
  return { mine, opp };
}
