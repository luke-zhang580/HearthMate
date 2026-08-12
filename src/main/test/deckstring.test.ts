import test from 'node:test';
import assert from 'node:assert/strict';
import { decodeDeckstring, extractDeckstring } from '../deckstring';

const SAMPLE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

test('decode real constructed deckstring', () => {
  const def = decodeDeckstring(SAMPLE);
  assert.equal(def.heroes.length, 1);
  assert.ok(def.format >= 1 && def.format <= 4);
  const total = def.cards.reduce((s, [, c]) => s + c, 0);
  assert.equal(total, 30);
  for (const [dbf, count] of def.cards) {
    assert.ok(dbf > 0);
    assert.ok(count >= 1 && count <= 2);
  }
});

test('reject garbage input', () => {
  assert.throws(() => decodeDeckstring('hello world!!'));
});

test('extract deckstring from share text', () => {
  const text = ['### 学徒圣骑士', '# 职业: 圣骑士', '# 模式: 标准', '#', SAMPLE, '#', '# 想使用这套牌吗？'].join('\n');
  assert.equal(extractDeckstring(text), SAMPLE);
  assert.equal(extractDeckstring('no deck here'), null);
});
