import test from 'node:test';
import assert from 'node:assert/strict';
import {
  adoptHandBuffs,
  applyHandAttach,
  clearHandBuffs,
  detachEnchant,
  handBuffVMs,
  poolMatchesGroup,
  specialPoolKeyOf,
} from '../hs/handPools';

test('poolMatchesGroup：必须全中，3/4 不算', () => {
  const g = new Set(['RLK_570t1', 'RLK_570t2', 'RLK_570t3', 'CORE_RLK_570t1']);
  assert.equal(poolMatchesGroup(['RLK_570t1', 'RLK_570t2'], g), true);
  assert.equal(poolMatchesGroup(['RLK_570t1', 'ZZZ'], g), false);
  assert.equal(poolMatchesGroup(['RLK_570t1', 'RLK_570t2', 'RLK_570t3', 'ZZZ'], g), false);
  assert.equal(poolMatchesGroup(['RLK_570t1'], g), true);
});

test('specialPoolKeyOf：CONCOCTIONS 命中', () => {
  const groups = { CONCOCTIONS: ['RLK_570t1', 'RLK_570t2', 'RLK_570t3', 'RLK_570t4', 'RLK_570t5'] };
  assert.equal(specialPoolKeyOf(['RLK_570t1', 'CORE_RLK_570t2'], groups), 'CONCOCTIONS');
  assert.equal(specialPoolKeyOf(['CS2_029'], groups), undefined);
});

test('applyHandAttach / detach / clear', () => {
  const state = {
    enchParent: new Map<number, number>(),
    enchCards: new Map<number, string>(),
    buffs: new Map<number, Map<number, string>>(),
  };
  applyHandAttach(state, { enchId: 80, parentId: 60, cardId: 'EX1_009e', parentInOppHand: true });
  assert.equal(state.enchParent.get(80), 60);
  assert.equal(state.buffs.get(60)?.get(80), 'EX1_009e');
  applyHandAttach(state, { enchId: 80, parentId: 61, cardId: 'EX1_009e', parentInOppHand: true });
  assert.equal(state.buffs.get(60)?.has(80), false);
  detachEnchant(state, 80);
  assert.equal(state.enchParent.has(80), false);
  assert.equal(state.enchCards.has(80), false);
  applyHandAttach(state, { enchId: 81, parentId: 62, cardId: 'X', parentInOppHand: true });
  clearHandBuffs(state, 62);
  assert.equal(state.buffs.has(62), false);
  assert.deepEqual(
    handBuffVMs(
      new Map([
        [1, 'A'],
        [2, 'B'],
      ]),
      (id) => `n-${id}`,
    ).map((b) => b.name),
    ['n-A', 'n-B'],
  );
});

test('adoptHandBuffs：父卡后进手才可见 buff', () => {
  const state = {
    enchParent: new Map<number, number>(),
    enchCards: new Map<number, string>(),
    buffs: new Map<number, Map<number, string>>(),
  };
  applyHandAttach(state, { enchId: 80, parentId: 60, cardId: 'EX1_009e', parentInOppHand: false });
  assert.equal(state.buffs.has(60), false);
  adoptHandBuffs(state, 60);
  assert.equal(state.buffs.get(60)?.get(80), 'EX1_009e');
});
