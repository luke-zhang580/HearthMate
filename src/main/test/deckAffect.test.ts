import test from 'node:test';
import assert from 'node:assert/strict';
import { cardMatchesDeckAffect, deckAffectHeadingKey, deckAffectOf } from '../hs/deckAffect';

test('deckAffectOf：CORE_ 前缀归一化；只收录已核实减费/加成卡', () => {
  assert.equal(deckAffectOf('EX1_145')?.affect, 'costReduce');
  assert.equal(deckAffectOf('CORE_EX1_145')?.source, 'hand');
  assert.equal(deckAffectOf('BRM_028')?.source, 'hand');
  assert.equal(deckAffectOf('ONY_017')?.race, 'DRAGON');
  assert.equal(deckAffectOf('SW_315')?.source, 'hand');
  assert.equal(deckAffectOf('SW_315')?.affect, 'buff');
  assert.equal(deckAffectOf('BT_002')?.type, 'SPELL');
  assert.equal(deckAffectOf('ULD_726')?.mechanic, 'SECRET');
  assert.equal(deckAffectOf('CS2_029'), undefined);
  // 只抽不改费：不得进减费表
  assert.equal(deckAffectOf('UNG_020'), undefined);
  assert.equal(deckAffectOf('AV_213'), undefined);
  assert.equal(deckAffectOf('BAR_876'), undefined);
  assert.equal(deckAffectOf('DRG_323'), undefined);
});

test('cardMatchesDeckAffect：手牌法术命中准备，随从不命中', () => {
  const rule = deckAffectOf('EX1_145')!;
  assert.equal(cardMatchesDeckAffect({ type: 'SPELL', cost: 4, name: 'Fireball' }, rule), true);
  assert.equal(cardMatchesDeckAffect({ type: 'MINION', cost: 4, name: 'Yeti' }, rule), false);
});

test('deckAffectHeadingKey', () => {
  assert.equal(deckAffectHeadingKey('costReduce'), 'pop.costReduce');
  assert.equal(deckAffectHeadingKey('buff'), 'pop.deckBuff');
  assert.equal(deckAffectHeadingKey(undefined), 'pop.affected');
});
