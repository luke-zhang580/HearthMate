import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CORPSE_COUNTER_CARDS,
  defaultCounterModes,
  DRAGON_COUNTER_CARDS,
  EXCAVATE_COUNTER_CARDS,
  SCHOOL_COUNTER_CARDS,
  idsTouchCounter,
  sanitizeCounterModes,
  shouldShowCounter,
  SPECIAL_COUNTER_IDS,
} from '../hs/specialCounters';

test('defaultCounterModes: 11 项双方均为 auto', () => {
  const modes = defaultCounterModes();
  assert.equal(SPECIAL_COUNTER_IDS.length, 11);
  for (const id of SPECIAL_COUNTER_IDS) {
    assert.deepEqual(modes[id], { mine: 'auto', opp: 'auto' });
  }
});

test('sanitizeCounterModes: 非法键/值丢弃，合法覆盖', () => {
  assert.equal(sanitizeCounterModes(null), undefined);
  assert.equal(sanitizeCounterModes([]), undefined);
  const out = sanitizeCounterModes({
    corpses: { mine: 'always', opp: 'never' },
    nosuch: { mine: 'always', opp: 'always' },
    dragons: { mine: 'maybe', opp: 'always' },
    fatigue: { mine: 'never' },
  });
  assert.ok(out);
  assert.deepEqual(out.corpses, { mine: 'always', opp: 'never' });
  assert.deepEqual(out.dragons, { mine: 'auto', opp: 'always' });
  assert.deepEqual(out.fatigue, { mine: 'never', opp: 'auto' });
  assert.deepEqual(out.played, { mine: 'auto', opp: 'auto' });
});

test('shouldShowCounter: never 压过 auto；always 显示 0', () => {
  assert.equal(shouldShowCounter('never', true), false);
  assert.equal(shouldShowCounter('always', false), true);
  assert.equal(shouldShowCounter('auto', false), false);
  assert.equal(shouldShowCounter('auto', true), true);
  assert.equal(shouldShowCounter(undefined, true), true);
});

test('idsTouchCounter: CORE_ 归一化；挖掘白名单不含 Excavated Evil', () => {
  assert.equal(idsTouchCounter(['CORE_TOY_385'], DRAGON_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['ONY_005'], DRAGON_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['TST_DRAGON'], DRAGON_COUNTER_CARDS), false);
  assert.equal(idsTouchCounter(['WW_001', 'DEEP_033'], EXCAVATE_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['LOE_111', 'TSC_911'], EXCAVATE_COUNTER_CARDS), false);
  assert.equal(EXCAVATE_COUNTER_CARDS.has('WW_003'), false, 'Bounty Board 只减费，不进层级白名单');
  assert.equal(idsTouchCounter(['END_005'], CORPSE_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['RLK_035'], CORPSE_COUNTER_CARDS), false, 'DK 尸体卡走职业 Auto，不进非 DK 白名单');
  assert.equal(idsTouchCounter(['DED_524', 'CORE_TTN_071'], SCHOOL_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['CS2_029'], SCHOOL_COUNTER_CARDS), false);
});
