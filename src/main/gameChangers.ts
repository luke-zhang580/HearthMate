/**
 * 本局关键牌摘要：任务/地标/泰坦/目标，以及仍在场的传说随从。
 * 不是 Firestone 的逐卡白名单；日志能证明「还在场上改变对局」才收录。
 * 奥秘、武器不进这里（各有独立区块）。
 */
import type { BoardVM, EffectVM, EffectsVM, GameChangerVM, GameChangersVM } from './types';
import { compareCardName } from './collate';

const IMPACT_MECHANICS = new Set([
  'QUEST',
  'QUESTLINE',
  'SIDEQUEST',
  'OBJECTIVE',
  'TITAN',
  'LOCATION',
  'COLOSSAL',
  'START_OF_GAME',
]);

const MAX_SIDE = 8;

export type GameChangerCardInfo = {
  name?: string;
  cost?: number;
  rarity?: string;
  mechanics?: readonly string[];
  type?: string;
};

function mechanicReason(mechanics: readonly string[] | undefined): GameChangerVM['reason'] | null {
  if (!mechanics?.length) return null;
  const upper = mechanics.map((m) => m.toUpperCase());
  if (upper.some((m) => m === 'QUEST' || m === 'QUESTLINE' || m === 'SIDEQUEST')) return 'quest';
  if (upper.some((m) => m === 'LOCATION')) return 'location';
  if (upper.some((m) => m === 'TITAN' || m === 'COLOSSAL')) return 'titan';
  if (upper.some((m) => m === 'OBJECTIVE' || m === 'START_OF_GAME')) return 'objective';
  if (upper.some((m) => IMPACT_MECHANICS.has(m))) return 'objective';
  return null;
}

function pushUnique(list: GameChangerVM[], item: GameChangerVM): void {
  if (list.some((x) => x.cardId === item.cardId)) return;
  if (list.length >= MAX_SIDE) return;
  list.push(item);
}

function fromEffect(e: EffectVM): GameChangerVM | null {
  if (e.kind !== 'quest' && e.kind !== 'location') return null;
  return { cardId: e.cardId, name: e.name, cost: e.cost, reason: e.kind };
}

function fromBoardCard(
  cardId: string,
  name: string,
  cost: number,
  info: GameChangerCardInfo | undefined,
): GameChangerVM | null {
  const mech = mechanicReason(info?.mechanics);
  if (mech) {
    return { cardId, name: info?.name ?? name, cost: info?.cost ?? cost, reason: mech };
  }
  if ((info?.rarity ?? '').toUpperCase() === 'LEGENDARY' && (info?.type ?? 'MINION') === 'MINION') {
    return { cardId, name: info?.name ?? name, cost: info?.cost ?? cost, reason: 'legendary' };
  }
  return null;
}

function fromPlayedCard(
  cardId: string,
  name: string,
  info: GameChangerCardInfo | undefined,
): GameChangerVM | null {
  const mech = mechanicReason(info?.mechanics);
  if (mech) {
    return { cardId, name: info?.name ?? name, cost: info?.cost ?? 0, reason: mech };
  }
  if ((info?.rarity ?? '').toUpperCase() === 'LEGENDARY') {
    return { cardId, name: info?.name ?? name, cost: info?.cost ?? 0, reason: 'legendary' };
  }
  return null;
}

export function gameChangersFrom(opts: {
  effects: EffectsVM | null | undefined;
  board: BoardVM | null | undefined;
  playedMine?: readonly { cardId: string; name: string }[];
  playedOpp?: readonly { cardId: string; name: string }[];
  lookup: (cardId: string) => GameChangerCardInfo | undefined;
}): GameChangersVM | null {
  const mine: GameChangerVM[] = [];
  const opp: GameChangerVM[] = [];
  for (const e of opts.effects?.mine ?? []) {
    const vm = fromEffect(e);
    if (vm) pushUnique(mine, vm);
  }
  for (const e of opts.effects?.opp ?? []) {
    const vm = fromEffect(e);
    if (vm) pushUnique(opp, vm);
  }
  for (const m of opts.board?.mine ?? []) {
    const vm = fromBoardCard(m.cardId, m.name, m.cost, opts.lookup(m.cardId));
    if (vm) pushUnique(mine, vm);
  }
  for (const m of opts.board?.opp ?? []) {
    const vm = fromBoardCard(m.cardId, m.name, m.cost, opts.lookup(m.cardId));
    if (vm) pushUnique(opp, vm);
  }
  for (const p of opts.playedMine ?? []) {
    const vm = fromPlayedCard(p.cardId, p.name, opts.lookup(p.cardId));
    if (vm) pushUnique(mine, vm);
  }
  for (const p of opts.playedOpp ?? []) {
    const vm = fromPlayedCard(p.cardId, p.name, opts.lookup(p.cardId));
    if (vm) pushUnique(opp, vm);
  }
  if (!mine.length && !opp.length) return null;
  const sortFn = (a: GameChangerVM, b: GameChangerVM) =>
    a.cost - b.cost || compareCardName(a.name, b.name);
  mine.sort(sortFn);
  opp.sort(sortFn);
  return { mine, opp };
}
