import test from 'node:test';
import assert from 'node:assert/strict';
import {
  applyBaconSubsetTag,
  parseMemRaceInts,
  raceFromBaconSubsetTag,
  raceFromTagRaceInt,
  tribesForDisplay,
} from '../bgTribes';

test('raceFromBaconSubsetTag：白名单与别名；未知丢弃', () => {
  assert.equal(raceFromBaconSubsetTag('BACON_SUBSET_MURLOC'), 'MURLOC');
  assert.equal(raceFromBaconSubsetTag('BACON_SUBSET_MECHANICAL'), 'MECH');
  assert.equal(raceFromBaconSubsetTag('BACON_SUBSET_PET'), 'BEAST');
  assert.equal(raceFromBaconSubsetTag('BACON_SUBSET_HUMAN'), null);
  assert.equal(raceFromBaconSubsetTag('RESOURCES'), null);
});

test('applyBaconSubsetTag：value>0 加入，0 删除', () => {
  const set = new Set<string>();
  assert.equal(applyBaconSubsetTag(set, 'BACON_SUBSET_DRAGON', 1), true);
  assert.deepEqual([...set], ['DRAGON']);
  applyBaconSubsetTag(set, 'BACON_SUBSET_DRAGON', 0);
  assert.equal(set.size, 0);
});

test('raceFromTagRaceInt / parseMemRaceInts：只收战棋部落', () => {
  assert.equal(raceFromTagRaceInt(14), 'MURLOC');
  assert.equal(raceFromTagRaceInt(20), 'BEAST');
  assert.equal(raceFromTagRaceInt(1), null);
  assert.deepEqual(parseMemRaceInts([20, 14, 20, 99, '18']), ['BEAST', 'ELEMENTAL', 'MURLOC']);
});

test('tribesForDisplay：权威列表优先，否则已见近似', () => {
  assert.deepEqual(tribesForDisplay(['MURLOC', 'BEAST'], ['DRAGON']), {
    races: ['BEAST', 'MURLOC'],
    approx: false,
  });
  assert.deepEqual(tribesForDisplay(undefined, ['PIRATE', 'NAGA']), {
    races: ['NAGA', 'PIRATE'],
    approx: true,
  });
  assert.deepEqual(tribesForDisplay([], []), { races: [], approx: false });
});
