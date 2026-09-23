import test from 'node:test';
import assert from 'node:assert/strict';
import { Race } from '@firestone-hs/reference-data';
import {
  applyBaconSubsetTag,
  BG_TAG_RACE_INT,
  BG_TRIBE_RACES,
  BG_TRIBES_WITHOUT_RACE_INT,
  isBgTribeRaceInt,
  MAX_VALID_TRIBES,
  parseMemRaceInts,
  raceFromBaconSubsetTag,
  raceFromTagRaceInt,
  racesToValidTribes,
  tribesForDisplay,
} from '../shared/bgTribes.js';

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

test('racesToValidTribes：BACON_SUBSET 序列 → Race 整型；空集合=未知不传空数组', () => {
  const set = new Set<string>();
  applyBaconSubsetTag(set, 'BACON_SUBSET_MURLOC', 1);
  applyBaconSubsetTag(set, 'BACON_SUBSET_MECHANICAL', 1);
  applyBaconSubsetTag(set, 'BACON_SUBSET_PET', 1);
  applyBaconSubsetTag(set, 'BACON_SUBSET_HUMAN', 1);
  assert.deepEqual(racesToValidTribes(set), [14, 17, 20], 'MURLOC=14 MECH=17 BEAST=20');
  applyBaconSubsetTag(set, 'BACON_SUBSET_MURLOC', 0);
  assert.deepEqual(racesToValidTribes(set), [17, 20]);
  assert.equal(racesToValidTribes(new Set()), undefined, '空集合表示未知');
  assert.equal(racesToValidTribes([]), undefined);
  assert.equal(racesToValidTribes(undefined), undefined);
  assert.equal(racesToValidTribes(['HUMAN', 'ALL']), undefined);
  assert.ok(isBgTribeRaceInt(14));
  assert.equal(isBgTribeRaceInt(6), false, 'HUMAN 不是酒馆部落');
  assert.equal(isBgTribeRaceInt(1.5), false);
});

test('B-17：TAG_RACE_INT 与 @firestone-hs/reference-data Race 逐值一致；parseMemRaceInts 上限 = MAX_VALID_TRIBES', () => {
  for (const [n, race] of Object.entries(BG_TAG_RACE_INT)) {
    assert.equal(Race[race as keyof typeof Race], Number(n), `${race} 的 Race 整型应为 ${n}`);
    assert.equal(Race[Number(n)], race, `Race[${n}] 应为 ${race}`);
  }
  assert.equal(MAX_VALID_TRIBES, BG_TRIBE_RACES.length, '上限 = 会进酒馆的部落数');
  const withInt = BG_TRIBE_RACES.length - BG_TRIBES_WITHOUT_RACE_INT.length;
  assert.equal(Object.keys(BG_TAG_RACE_INT).length, withInt, '映射表覆盖全部已知整型的部落');
  const all = Object.keys(BG_TAG_RACE_INT).map(Number);
  assert.equal(parseMemRaceInts(all).length, withInt, '有整型的部落全部保留（以前写死 8 会截断）');
  assert.equal(parseMemRaceInts([...all, ...all]).length, withInt, '重复不撑大');
});

test('CR-16 / B3-17：ABERRATION（畸变）进白名单，TAG_RACE 整型 126', () => {
  assert.equal(BG_TAG_RACE_INT[126], 'ABERRATION');
  assert.deepEqual(parseMemRaceInts([126]), ['ABERRATION'], '侧车报上来的畸变不再被丢掉');
  assert.equal(raceFromBaconSubsetTag('BACON_SUBSET_ABERRATION'), 'ABERRATION');
  assert.ok(BG_TRIBE_RACES.includes('ABERRATION'));
  assert.deepEqual(tribesForDisplay(['ABERRATION', 'MECH'], []), {
    races: ['ABERRATION', 'MECH'],
    approx: false,
  });
  for (const race of BG_TRIBES_WITHOUT_RACE_INT) {
    assert.equal(
      race in Race,
      false,
      `${race} 在 reference-data 里有了整型，该补进 BG_TAG_RACE_INT`,
    );
  }
});
