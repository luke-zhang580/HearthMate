import test from 'node:test';
import assert from 'node:assert/strict';
import {
  diedAfterMyLastTurn,
  handAffectCards,
  lastPlayedTurnOf,
  remainingDrawPoolCards,
  resolveDeckAffectRelated,
} from '../trackerRelated';
import type { CardData } from '../cards';
import type { DeckEntry } from '../trackerModel';
import { deckAffectOf } from '../hs/deckAffect';

const fireball = { id: 'CS2_029', name: 'Fireball', cost: 4, type: 'SPELL' } as CardData;
const yeti = { id: 'CS2_182', name: 'Yeti', cost: 4, type: 'MINION' } as CardData;
const secret = {
  id: 'EX1_287',
  name: 'Counterspell',
  cost: 3,
  type: 'SPELL',
  mechanics: ['SECRET'],
} as CardData;

test('remainingDrawPoolCards：只收 remaining>0 且命中过滤', () => {
  const entries: DeckEntry[] = [
    { dbfId: 1, initial: 2, remaining: 1 },
    { dbfId: 2, initial: 1, remaining: 0 },
    { dbfId: 3, initial: 1, remaining: 1 },
  ];
  const byDbf: Record<number, CardData> = { 1: fireball, 2: secret, 3: yeti };
  const cards = remainingDrawPoolCards(entries, (id) => byDbf[id], { type: 'SPELL' });
  assert.deepEqual(
    cards.map((c) => c.id),
    ['CS2_029'],
  );
});

test('handAffectCards：Preparation 只命中手法', () => {
  const rule = deckAffectOf('EX1_145')!;
  const cards = handAffectCards(
    ['CS2_029', 'CS2_182', 'CS2_029'],
    (id) => {
      if (id === 'CS2_029') return fireball;
      if (id === 'CS2_182') return yeti;
      return undefined;
    },
    rule,
  );
  assert.deepEqual(
    cards.map((c) => c.id),
    ['CS2_029'],
  );
});

test('resolveDeckAffectRelated：手牌加成优先于抽牌池，避免 Bannerman 误标牌库', () => {
  const hand = resolveDeckAffectRelated({
    cardId: 'SW_315',
    hasImportedDeck: true,
    remainingDraw: () => [yeti],
    handCards: () => [yeti],
  });
  assert.equal(hand?.kind, 'affected');
  assert.equal(hand?.affectKind, 'buff');

  const emptyHand = resolveDeckAffectRelated({
    cardId: 'SW_315',
    hasImportedDeck: true,
    remainingDraw: () => [yeti],
    handCards: () => [],
  });
  assert.equal(emptyHand?.kind, 'drawpool');
  assert.equal(emptyHand?.affectKind, undefined);

  const flow = resolveDeckAffectRelated({
    cardId: 'BT_002',
    hasImportedDeck: true,
    remainingDraw: () => [fireball],
    handCards: () => [],
  });
  assert.equal(flow?.kind, 'affected');
  assert.equal(flow?.affectKind, 'costReduce');

  const skip = resolveDeckAffectRelated({
    cardId: 'CS2_029',
    hasImportedDeck: true,
    remainingDraw: () => [],
    handCards: () => [],
  });
  assert.equal(skip, undefined);
});

test('diedAfterMyLastTurn / lastPlayedTurnOf', () => {
  assert.equal(diedAfterMyLastTurn([3], 4, true), true);
  assert.equal(diedAfterMyLastTurn([2], 4, true), false);
  assert.equal(lastPlayedTurnOf('me', 4, true), 2);
  assert.equal(lastPlayedTurnOf('opp', 4, true), 3);
  assert.equal(lastPlayedTurnOf('me', 0, false), null);
});
