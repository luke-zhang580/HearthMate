import test from 'node:test';
import assert from 'node:assert/strict';
import { boardVMFrom, graveVMFrom, sideGraveVM } from '../trackerViews';
import type { GraveEntry } from '../trackerModel';
import type { CardData } from '../cards';

const yeti = { id: 'CS2_182', name: 'Yeti', cost: 4, type: 'MINION' } as CardData;

test('sideGraveVM / graveVMFrom：按 kind 再按费排序', () => {
  const mine = new Map<string, GraveEntry>([
    ['CS2_182\0died', { cardId: 'CS2_182', count: 2, kind: 'died' }],
    ['CS2_029\0discarded', { cardId: 'CS2_029', count: 1, kind: 'discarded' }],
  ]);
  const get = (id: string) =>
    id === 'CS2_182' ? yeti : ({ id, name: id, cost: 3, type: 'SPELL' } as CardData);
  const rows = sideGraveVM(mine, get);
  assert.equal(rows[0].kind, 'died');
  assert.equal(rows[1].kind, 'discarded');
  const vm = graveVMFrom(mine, new Map(), get);
  assert.equal(vm?.mine.length, 2);
  assert.equal(vm?.pools?.resurrect.count, 2);
});

test('boardVMFrom：战棋不下发；构筑按入场序分边', () => {
  assert.equal(
    boardVMFrom(true, new Map(), 1, () => undefined),
    null,
  );
  const minions = new Map([
    [8, { controller: 2, cardId: 'CS2_182', seq: 2 }],
    [7, { controller: 1, cardId: 'CS2_182', seq: 1 }],
  ]);
  const vm = boardVMFrom(false, minions, 1, () => yeti);
  assert.equal(vm?.mine[0].entityId, 7);
  assert.equal(vm?.opp[0].entityId, 8);
  const withCombat = boardVMFrom(
    false,
    minions,
    1,
    () => yeti,
    (id) => (id === 7 ? { atk: 4, health: 5, damage: 1, taunt: true, stealth: true } : undefined),
  );
  assert.equal(withCombat?.mine[0].atk, 4);
  assert.equal(withCombat?.mine[0].health, 4);
  assert.equal(withCombat?.mine[0].taunt, true);
  assert.equal(withCombat?.mine[0].stealth, true);
});
