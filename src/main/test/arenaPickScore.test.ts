import test from 'node:test';
import assert from 'node:assert/strict';
import {
  arenaDeckAdj,
  arenaOfferWrTone,
  isArenaCardId,
  lookupArenaStat,
  parseArenaDraftChoices,
  pickArenaCloudMap,
  scoreArenaOffer,
  withArenaCloudWr,
  arenaListCloudMap,
  arenaCurrentOffer,
  arenaOfferLookupFromCard,
  arenaCardCost,
  arenaPickedCardIds,
  arenaActiveDraftRun,
  arenaOfferCanBuild,
  arenaCloudStatsOrEmpty,
  arenaHasDraftChoices,
  type ArenaOfferLookupCard,
} from '../arenaPickScore';
import { ARENA_MIN_WR_SAMPLE, type ArenaCardCloudStat } from '../cloudStats';

const lookupDb: Record<string, ArenaOfferLookupCard> = {
  CS2_029: { name: 'Fireball', cost: 4, cardClass: 'MAGE', type: 'SPELL' },
  EX1_116: { name: 'Leeroy', cost: 5, cardClass: 'NEUTRAL', type: 'MINION', races: ['DRAGON'] },
  NEW1_019: { name: 'Knife Juggler', cost: 2, cardClass: 'NEUTRAL', type: 'MINION' },
  DRAGON_A: { name: 'Dragon A', cost: 3, races: ['DRAGON'] },
  DRAGON_B: { name: 'Dragon B', cost: 3, races: ['DRAGON'] },
  DRAGON_C: { name: 'Dragon C', cost: 4, races: ['DRAGON'] },
  HERO_08: { name: 'Jaina', cost: 0, type: 'HERO' },
};

const lookup = (id: string) => lookupDb[id];

test('parseArenaDraftChoices: 恰好 3 张合法 id', () => {
  assert.deepEqual(parseArenaDraftChoices(['CS2_029', 'EX1_116', 'NEW1_019']), [
    'CS2_029',
    'EX1_116',
    'NEW1_019',
  ]);
  assert.equal(parseArenaDraftChoices(['CS2_029', 'EX1_116']), null);
  assert.equal(parseArenaDraftChoices(['CS2_029', 'EX1_116', 'HERO_08bp']), null);
  assert.equal(parseArenaDraftChoices(['CS2_029', 'EX1_116', '']), null);
  assert.equal(parseArenaDraftChoices(['CS2_029', 'EX1_116', 1]), null);
  assert.equal(parseArenaDraftChoices(null), null);
  assert.equal(arenaHasDraftChoices(['CS2_029', 'EX1_116', 'NEW1_019']), true);
  assert.equal(arenaHasDraftChoices(['CS2_029', 'EX1_116']), false);
  assert.equal(arenaHasDraftChoices(null), false);
  assert.equal(arenaOfferCanBuild(['CS2_029', 'EX1_116', 'NEW1_019'], {}), true);
  assert.equal(arenaOfferCanBuild(null, {}), false);
  assert.equal(arenaOfferCanBuild(['CS2_029', 'EX1_116', 'NEW1_019'], null), false);
  assert.equal(arenaCloudStatsOrEmpty(undefined).size, 0);
  const filled = new Map([['CS2_029', { wr: 50, n: 100 }]]);
  assert.equal(arenaCloudStatsOrEmpty(filled), filled);
  assert.equal(arenaCardCost(4), 4);
  assert.equal(arenaCardCost(undefined), 0);
  assert.equal(arenaCardCost(null), 0);
});

test('pickArenaCloudMap：已知 mode 不交叉回退；未知才可回退有数据的表', () => {
  const normal = new Map([['A', { deckWr: 1 }]]);
  const underground = new Map([['B', { deckWr: 2 }]]);
  assert.equal(pickArenaCloudMap('normal', { normal, underground }).map, normal);
  assert.equal(pickArenaCloudMap('underground', { normal, underground: null }).map, null);
  assert.equal(
    pickArenaCloudMap(undefined, { normal, underground: null }, { fallbackWhenUnknown: true }).map,
    normal,
  );
  assert.equal(pickArenaCloudMap(undefined, { normal, underground }).map, null);
});

test('arenaListCloudMap：已结束不下发；进行中不交叉回退', () => {
  const normal = new Map([['A', 1]]);
  const underground = new Map([['B', 2]]);
  assert.equal(arenaListCloudMap(true, 'normal', { normal, underground }), null);
  assert.equal(arenaListCloudMap(false, 'normal', { normal, underground }), normal);
  assert.equal(arenaListCloudMap(false, 'underground', { normal, underground: null }), null);
  assert.equal(arenaListCloudMap(false, undefined, { normal, underground }), null);
});

test('arenaCurrentOffer：仅当前未结束 run 才构造 offer', () => {
  let made = 0;
  const make = () => {
    made += 1;
    return { cards: 3 };
  };
  assert.deepEqual(arenaCurrentOffer(false, 'r1', 'r1', make), { cards: 3 });
  assert.equal(made, 1);
  assert.equal(arenaCurrentOffer(true, 'r1', 'r1', make), undefined);
  assert.equal(arenaCurrentOffer(false, 'r1', 'r2', make), undefined);
  assert.equal(arenaCurrentOffer(false, 'r1', undefined, make), undefined);
  assert.equal(made, 1);
});

test('arenaOfferLookupFromCard：缺卡不下发', () => {
  assert.equal(arenaOfferLookupFromCard(undefined), undefined);
  assert.deepEqual(
    arenaOfferLookupFromCard({
      name: 'Fireball',
      cost: 4,
      cardClass: 'MAGE',
      type: 'SPELL',
    }),
    { name: 'Fireball', cost: 4, cardClass: 'MAGE', classes: undefined, type: 'SPELL', races: undefined },
  );
});

test('arenaPickedCardIds：缺 picks 当空', () => {
  assert.deepEqual(arenaPickedCardIds([{ cardId: 'CS2_029' }, { cardId: 'EX1_116' }]), [
    'CS2_029',
    'EX1_116',
  ]);
  assert.deepEqual(arenaPickedCardIds(undefined), []);
  assert.deepEqual(arenaPickedCardIds([]), []);
});

test('arenaActiveDraftRun：已结束或缺失不算进行中', () => {
  assert.deepEqual(arenaActiveDraftRun({ id: 'r1', done: false }), { id: 'r1', done: false });
  assert.equal(arenaActiveDraftRun({ id: 'r1', done: true }), undefined);
  assert.equal(arenaActiveDraftRun(undefined), undefined);
  assert.equal(arenaActiveDraftRun(null), undefined);
});

test('arenaOfferWrTone：56/45 分界', () => {
  assert.equal(arenaOfferWrTone(56), 'wr-high');
  assert.equal(arenaOfferWrTone(45), 'wr-mid');
  assert.equal(arenaOfferWrTone(44.9), 'wr-low');
});

test('isArenaCardId: 英雄技能排除，CORE_ 复刻保留', () => {
  assert.equal(isArenaCardId('CORE_CS2_029'), true);
  assert.equal(isArenaCardId('HERO_08'), true);
  assert.equal(isArenaCardId('HERO_08bp'), false);
  assert.equal(isArenaCardId('x'), false);
});

test('lookupArenaStat: CORE_/VAN_ 归一化后命中', () => {
  const stats = new Map<string, ArenaCardCloudStat>([['CS2_029', { deckWr: 60, deckN: 100 }]]);
  assert.equal(lookupArenaStat(stats, 'CORE_CS2_029')?.deckWr, 60);
  assert.equal(lookupArenaStat(stats, 'VAN_CS2_029')?.deckWr, 60);
});

test('withArenaCloudWr：deck 优先；样本不足不下分；CORE_ 可命中', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 61, deckN: ARENA_MIN_WR_SAMPLE, drawnWr: 40, drawnN: ARENA_MIN_WR_SAMPLE }],
    ['EX1_116', { drawnWr: 52, drawnN: ARENA_MIN_WR_SAMPLE }],
    ['NEW1_019', { deckWr: 99, deckN: ARENA_MIN_WR_SAMPLE - 1 }],
  ]);
  assert.deepEqual(withArenaCloudWr('CS2_029', 'Fireball', 4, stats), {
    cardId: 'CS2_029',
    name: 'Fireball',
    cost: 4,
    wr: 61,
    wrN: ARENA_MIN_WR_SAMPLE,
    wrKind: 'deck',
  });
  assert.deepEqual(withArenaCloudWr('CORE_CS2_029', 'Fireball', 4, stats).wrKind, 'deck');
  assert.equal(withArenaCloudWr('EX1_116', 'Leeroy', 5, stats).wrKind, 'drawn');
  assert.equal(withArenaCloudWr('NEW1_019', 'Knife Juggler', 2, stats).wr, undefined);
  assert.deepEqual(withArenaCloudWr('CS2_029', 'Fireball', 4, null), {
    cardId: 'CS2_029',
    name: 'Fireball',
    cost: 4,
  });
});

test('scoreArenaOffer: 无样本不推荐、不造分', () => {
  const cards = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats: new Map(),
    lookup,
  });
  assert.equal(cards.length, 3);
  assert.equal(cards.every((c) => c.wr == null && !c.recommended), true);
  assert.equal(cards[0].name, 'Fireball');
});

test('scoreArenaOffer: Wilson 下界最高者推荐；小样本 100% 不压过稳定 60%', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 100, deckN: 1, offeredN: 10 }],
    ['EX1_116', { deckWr: 60, deckN: 500, offeredN: 200, pickRate: 40 }],
    ['NEW1_019', { drawnWr: 55, drawnN: ARENA_MIN_WR_SAMPLE, offeredN: 80 }],
  ]);
  const cards = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats,
    lookup,
  });
  assert.equal(cards[0].wr, undefined);
  assert.equal(cards[1].recommended, true);
  assert.equal(cards[1].wrKind, 'deck');
  assert.equal(cards[1].pickRate, 40);
  assert.equal(cards[2].wrKind, 'drawn');
  assert.equal(cards.filter((c) => c.recommended).length, 1);
});

test('arenaDeckAdj: 曲线缺口 / 同族 / 重复', () => {
  assert.equal(arenaDeckAdj('NEW1_019', lookup('NEW1_019'), [], lookup).adj, 0);
  const curve = arenaDeckAdj('NEW1_019', lookup('NEW1_019'), ['CS2_029'], lookup);
  assert.equal(curve.adj, 1.5);
  const tribe = arenaDeckAdj(
    'EX1_116',
    lookup('EX1_116'),
    ['DRAGON_A', 'DRAGON_B', 'DRAGON_C'],
    lookup,
  );
  assert.ok(tribe.adj >= 2);
  assert.deepEqual(tribe.synergies, ['DRAGON']);
  const dup = arenaDeckAdj('CS2_029', lookup('CS2_029'), ['CS2_029', 'CORE_CS2_029'], lookup);
  assert.equal(dup.adj, -3);
});

test('scoreArenaOffer: 卡组修正可改变推荐', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 56, deckN: 200, offeredN: 100 }],
    ['EX1_116', { deckWr: 55, deckN: 200, offeredN: 100 }],
    ['NEW1_019', { deckWr: 54, deckN: 200, offeredN: 100 }],
  ]);
  const without = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats,
    lookup,
  });
  assert.equal(without[0].recommended, true);
  const withTribe = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: ['DRAGON_A', 'DRAGON_B', 'DRAGON_C'],
    stats,
    lookup,
  });
  assert.equal(withTribe[1].recommended, true);
  assert.ok((withTribe[1].deckAdj ?? 0) > 0);
});
