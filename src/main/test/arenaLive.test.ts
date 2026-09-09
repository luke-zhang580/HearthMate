import test from 'node:test';
import assert from 'node:assert/strict';
import { buildArenaOfferFrom, scoreArenaRunPicks } from '../arenaLive';
import type { ArenaOfferLookupCard } from '../arenaPickScore';
import { ARENA_MIN_WR_SAMPLE, type ArenaCardCloudStat } from '../cloudStats';

const lookupDb: Record<string, ArenaOfferLookupCard> = {
  CS2_029: { name: 'Fireball', cost: 4, type: 'SPELL' },
  EX1_116: { name: 'Leeroy', cost: 5, type: 'MINION', races: ['DRAGON'] },
  NEW1_019: { name: 'Knife Juggler', cost: 2, type: 'MINION' },
};

const lookup = (id: string) => lookupDb[id];
const lookupCard = (id: string) => {
  const c = lookupDb[id];
  return c ? { name: c.name ?? id, cost: c.cost ?? 0, type: c.type, races: c.races } : undefined;
};

test('buildArenaOfferFrom：必须恰好 3 张侧车候选；否则不下发，不编造三选一', () => {
  assert.equal(
    buildArenaOfferFrom({
      rawChoices: ['CS2_029', 'EX1_116'],
      lookupCard,
      cardsDbPresent: true,
      maps: { normal: { global: null }, underground: { global: null } },
    }),
    undefined,
  );
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [] },
    maps: { normal: { global: null }, underground: { global: null } },
  });
  assert.equal(offer?.source, 'memory');
  assert.equal(offer?.cards.length, 3);
  assert.equal(
    offer?.cards.every((c) => c.wr == null && !c.recommended),
    true,
  );
});

test('buildArenaOfferFrom：有样本时打出三选一评分并只推荐一张', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 61, deckN: 200 }],
    ['EX1_116', { deckWr: 55, deckN: 200 }],
    ['NEW1_019', { deckWr: 50, deckN: 200 }],
  ]);
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'normal' },
    maps: { normal: { global: stats }, underground: { global: null } },
  });
  assert.equal(offer?.statsContext, 'global');
  assert.equal(offer?.cards[0].recommended, true);
  assert.ok((offer?.cards[0].rankScore ?? 0) > 0);
  assert.equal(offer?.statsMode, 'normal');
  assert.equal(offer?.cards.filter((c) => c.recommended).length, 1);
});

test('buildArenaOfferFrom：normal 模式 run 用 normal 表', () => {
  const normal = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 90, deckN: 200 }],
    ['EX1_116', { deckWr: 50, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
  ]);
  const underground = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 51, deckN: 200 }],
    ['EX1_116', { deckWr: 62, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
  ]);
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'normal' },
    maps: { normal: { global: normal }, underground: { global: underground } },
  });
  assert.equal(offer?.statsMode, 'normal');
  assert.equal(offer?.cards[0].recommended, true);
  assert.equal(offer?.cards[0].wr, 90);
});

test('buildArenaOfferFrom：未知模式回退「先有数据的表」（先地下后普通）并如实标注 statsMode（A-04）', () => {
  const normal = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 90, deckN: 200 }],
    ['EX1_116', { deckWr: 50, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
  ]);
  const underground = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 51, deckN: 200 }],
    ['EX1_116', { deckWr: 62, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
  ]);
  const both = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [] },
    maps: { normal: { global: normal }, underground: { global: underground } },
  });
  assert.equal(both?.statsMode, 'underground');
  assert.equal(both?.cards[1].recommended, true);
  assert.equal(both?.cards[0].wr, 51);
  // 旧行为把「未知」硬编码成地下城：地下表为空时整组无统计。现在回退到有数据的普通表。
  const normalOnly = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [] },
    maps: { normal: { global: normal }, underground: { global: null } },
  });
  assert.equal(normalOnly?.statsMode, 'normal');
  assert.equal(normalOnly?.cards[0].wr, 90);
  assert.equal(normalOnly?.cards[0].recommended, true);
  // 已标明地下城：地下表为空也绝不交叉回退到普通表
  const knownUg = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'underground' },
    maps: { normal: { global: normal }, underground: { global: null } },
  });
  // statsMode 如实标注为 underground（口径没变），但地下表缺失时整组无统计
  assert.equal(knownUg?.statsMode, 'underground');
  assert.equal(
    knownUg?.cards.every((c) => c.wr == null),
    true,
  );
});

test('buildArenaOfferFrom：rootOf 让 reprint id 命中根卡统计', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 61, deckN: 200 }],
    ['EX1_116', { deckWr: 50, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
  ]);
  const offer = buildArenaOfferFrom({
    rawChoices: ['LEG_FB', 'EX1_116', 'NEW1_019'],
    lookupCard: (id) =>
      id === 'LEG_FB' ? { name: 'Fireball reprint', cost: 4, type: 'SPELL' } : lookupCard(id),
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'underground' },
    maps: { normal: { global: null }, underground: { global: stats } },
    rootOf: (id) => (id === 'LEG_FB' ? 'CS2_029' : id),
  });
  assert.equal(offer?.cards[0].wr, 61);
  assert.equal(offer?.cards[0].recommended, true);
});

test('buildArenaOfferFrom：礼包子卡插在父卡后面且不抢推荐', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 61, deckN: 200 }],
    ['EX1_116', { deckWr: 50, deckN: 200 }],
    ['NEW1_019', { deckWr: 40, deckN: 200 }],
    ['CS2_024', { deckWr: 70, deckN: 200 }],
  ]);
  lookupDb.CS2_024 = { name: 'Frostbolt', cost: 2, type: 'SPELL' };
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    rawPackages: [['CS2_024'], [], []],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'underground' },
    maps: { normal: { global: null }, underground: { global: stats } },
  });
  assert.equal(offer?.cards.length, 4);
  assert.equal(offer?.cards[0].cardId, 'CS2_029');
  assert.equal(offer?.cards[0].recommended, true);
  assert.equal(offer?.cards[1].cardId, 'CS2_024');
  assert.equal(offer?.cards[1].isPackageCard, true);
  assert.equal(offer?.cards[1].packageOf, 'CS2_029');
  assert.equal(offer?.cards[1].recommended, false);
  assert.equal(offer?.cards[1].wr, 70);
});

test('buildArenaOfferFrom：无三选一时仍可展示礼包弹层列表', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_024', { deckWr: 58, deckN: 200 }],
    ['EX1_294', { deckWr: 52, deckN: 200 }],
  ]);
  lookupDb.CS2_024 = { name: 'Frostbolt', cost: 2, type: 'SPELL' };
  lookupDb.EX1_294 = { name: 'Mirror Entity', cost: 3, type: 'SPELL' };
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116'],
    rawPackagePopup: ['CS2_024', 'EX1_294'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: { done: false, picks: [], mode: 'underground' },
    maps: { normal: { global: null }, underground: { global: stats } },
  });
  assert.equal(offer?.cards.length, 2);
  assert.equal(
    offer?.cards.every((c) => c.isPackageCard && !c.recommended),
    true,
  );
  assert.equal(offer?.cards[0].cardId, 'CS2_024');
});

test('scoreArenaRunPicks：第 i 张只看见 0..i-1；无 picks 时按牌集快照展开', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 60, deckN: ARENA_MIN_WR_SAMPLE + 10 }],
    ['EX1_116', { deckWr: 58, deckN: ARENA_MIN_WR_SAMPLE + 10 }],
  ]);
  const rows = scoreArenaRunPicks({
    picks: [
      { cardId: 'CS2_029', name: 'Fireball' },
      { cardId: 'CS2_029', name: 'Fireball' },
    ],
    stats,
    lookup,
  });
  assert.equal(rows.length, 2);
  assert.equal(rows[0].deckAdj, undefined);
  assert.ok((rows[1].deckAdj ?? 0) < 0);
  assert.equal(
    rows.every((r) => r.recommended !== true),
    true,
  );

  const fromDeck = scoreArenaRunPicks({
    picks: [],
    deck: [{ cardId: 'EX1_116', count: 2 }],
    stats,
    lookup,
  });
  assert.equal(fromDeck.length, 2);
  assert.ok((fromDeck[1].deckAdj ?? 0) < 0);
});

test('buildArenaOfferFrom：已有牌用牌集快照，重复候选扣卡组修正', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 60, deckN: 200 }],
    ['EX1_116', { deckWr: 60, deckN: 200 }],
    ['NEW1_019', { deckWr: 60, deckN: 200 }],
  ]);
  const offer = buildArenaOfferFrom({
    rawChoices: ['CS2_029', 'EX1_116', 'NEW1_019'],
    lookupCard,
    cardsDbPresent: true,
    currentRun: {
      done: false,
      mode: 'normal',
      picks: [{ cardId: 'NEW1_019' }],
      deck: [{ cardId: 'CS2_029', count: 2 }],
    },
    maps: { normal: { global: stats }, underground: { global: null } },
  });
  const fireball = offer?.cards.find((c) => c.cardId === 'CS2_029');
  const leeroy = offer?.cards.find((c) => c.cardId === 'EX1_116');
  assert.ok((fireball?.deckAdj ?? 0) < 0);
  assert.ok((leeroy?.deckAdj ?? 0) >= (fireball?.deckAdj ?? 0));
});
