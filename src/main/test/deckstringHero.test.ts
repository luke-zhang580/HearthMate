import test from 'node:test';
import assert from 'node:assert/strict';
import { BASIC_HERO_CARD_ID, heroDbfForClass, playedToDeckCards } from '../deckstring';

test('heroDbfForClass / playedToDeckCards', () => {
  assert.equal(BASIC_HERO_CARD_ID.MAGE, 'HERO_08');
  assert.equal(
    heroDbfForClass('MAGE', (id) => (id === 'HERO_08' ? { dbfId: 637 } : undefined)),
    637,
  );
  assert.equal(
    heroDbfForClass('PRIEST', () => undefined),
    undefined,
  );
  assert.deepEqual(
    playedToDeckCards(
      [
        { cardId: 'A', count: 5 },
        { cardId: 'B', count: 1 },
        { cardId: 'missing', count: 1 },
      ],
      (id) => (id === 'A' ? { dbfId: 10 } : id === 'B' ? { dbfId: 11 } : undefined),
    ),
    [
      [10, 2],
      [11, 1],
    ],
  );
});
