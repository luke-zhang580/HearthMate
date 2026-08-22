import test from 'node:test';
import assert from 'node:assert/strict';
import {
  BASIC_HERO_CARD_ID,
  buildCollectionLedger,
  heroDbfForClass,
  playedToDeckCards,
} from '../collectionLedger';

test('buildCollectionLedger：卡组库与战绩去重合计', () => {
  const ledger = buildCollectionLedger({
    decks: [
      {
        cards: [
          { cardId: 'CS2_029', name: '火球术', cost: 4, dbfId: 315 },
          { cardId: 'CS2_032', name: '烈焰风暴', cost: 7, dbfId: 1004 },
        ],
      },
    ],
    matches: [
      {
        myPlayed: [{ cardId: 'CS2_029', name: '火球术', count: 2 }],
        oppPlayed: [{ cardId: 'EX1_277', name: '奥术飞弹', count: 1 }],
      },
    ],
    lookup: (id) =>
      id === 'CS2_029'
        ? { name: '火球术', cost: 4, dbfId: 315, cardClass: 'MAGE', rarity: 'FREE', type: 'SPELL' }
        : { name: id, cost: 1, dbfId: 1 },
  });
  assert.equal(ledger.deckCount, 1);
  assert.equal(ledger.matchCount, 1);
  const fireball = ledger.cards.find((c) => c.cardId === 'CS2_029');
  assert.ok(fireball);
  assert.equal(fireball!.fromDecks, 1);
  assert.equal(fireball!.fromMatches, 2);
  assert.equal(fireball!.cardClass, 'MAGE');
  assert.equal(fireball!.rarity, 'FREE');
  assert.equal(fireball!.type, 'SPELL');
  assert.ok(ledger.cards.some((c) => c.cardId === 'EX1_277'));
});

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
