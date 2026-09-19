import test from 'node:test';
import { cardIdLookupKeys } from '../../shared/cardId.js';
import assert from 'node:assert/strict';
import {
  arenaDeckAdj,
  arenaOfferWrTone,
  isArenaCardId,
  lookupArenaStat,
  lookupArenaStatForOffer,
  parseArenaDraftChoices,
  parseArenaDraftPackages,
  parseArenaPackagePopup,
  pickArenaCloudMap,
  scoreArenaOffer,
  withArenaCloudWr,
  arenaCurrentOffer,
  arenaOfferPreferLive,
  arenaOfferLookupFromCard,
  arenaCardCost,
  arenaPickedCardIds,
  arenaActiveDraftRun,
  arenaOfferCanBuild,
  arenaCloudStatsOrEmpty,
  arenaStatsAsMeta,
  mergeArenaMetaInto,
  scoreArenaPicksSequential,
  arenaHasDraftChoices,
  arenaLiveDeckCardIds,
  arenaHeroCardClass,
  arenaClassContext,
  arenaStatIdKeys,
  pickArenaStatBundle,
  arenaCurveBin,
  arenaRefKlass,
  arenaDraftActive,
  arenaDraftPanelVisible,
  resolveArenaLiveOffer,
  ARENA_LIST_LIMIT,
  arenaRunsToShow,
  arenaShowMoreVisible,
  arenaHeroLabel,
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
  assert.deepEqual(parseArenaDraftPackages([['CS2_029'], [], ['EX1_116', 'NEW1_019']]), [
    ['CS2_029'],
    [],
    ['EX1_116', 'NEW1_019'],
  ]);
  assert.equal(parseArenaDraftPackages([['CS2_029'], []]), null);
  assert.deepEqual(parseArenaDraftPackages([['x'], [], ['CS2_029']]), [[], [], ['CS2_029']]);
  assert.deepEqual(parseArenaPackagePopup(['CS2_029', 'EX1_116']), ['CS2_029', 'EX1_116']);
  assert.equal(parseArenaPackagePopup([]), null);
  assert.equal(arenaHasDraftChoices(['CS2_029', 'EX1_116', 'NEW1_019']), true);
  assert.equal(arenaHasDraftChoices(['CS2_029', 'EX1_116']), false);
  assert.equal(arenaHasDraftChoices(null), false);
  assert.equal(arenaOfferCanBuild(['CS2_029', 'EX1_116', 'NEW1_019'], {}), true);
  assert.equal(arenaOfferCanBuild(null, {}), false);
  assert.equal(arenaOfferCanBuild(['CS2_029', 'EX1_116', 'NEW1_019'], null), false);
  assert.equal(arenaRefKlass([{ klass: 'NEUTRAL' }, { klass: 'MAGE' }]), 'MAGE');
  assert.equal(arenaRefKlass([{ klass: 'NEUTRAL' }]), undefined);
  assert.equal(arenaDraftActive('DRAFT', 0), true);
  assert.equal(arenaDraftActive('TOURNAMENT', 3), true);
  assert.equal(arenaDraftActive('TOURNAMENT', 0), false);
  assert.equal(arenaDraftActive('DRAFT', 3, 'ACTIVE_DRAFT_DECK'), false);
  assert.equal(arenaDraftActive('DRAFT', 3, 'DRAFTING'), true);
  assert.equal(arenaDraftPanelVisible(true, true), false);
  assert.equal(arenaDraftPanelVisible(true, false), true);
  assert.equal(ARENA_LIST_LIMIT, 50);
  assert.equal(arenaRunsToShow([1, 2, 3], false, 2).length, 2);
  assert.equal(arenaRunsToShow([1, 2, 3], true, 2).length, 3);
  assert.equal(arenaShowMoreVisible(false, 51), true);
  assert.equal(arenaHeroLabel(undefined, 'HERO_08'), 'HERO_08');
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
  assert.equal(
    pickArenaCloudMap(undefined, { normal, underground }, { fallbackWhenUnknown: true }).map,
    underground,
  );
  assert.equal(pickArenaCloudMap(undefined, { normal, underground }).map, null);
});

test('pickArenaStatBundle：进行中未知 mode 可回退；已标明不交叉', () => {
  const normalGlobal = new Map([['A', { deckWr: 55, deckN: 200, offeredN: 100 }]]);
  const ugGlobal = new Map([['B', { deckWr: 60, deckN: 200, offeredN: 100 }]]);
  const maps = {
    normal: { global: normalGlobal, byClass: new Map() },
    underground: { global: ugGlobal, byClass: new Map() },
  };
  const unknown = pickArenaStatBundle({
    runMode: undefined,
    heroClass: 'WARRIOR',
    maps,
    fallbackWhenUnknown: true,
  });
  assert.equal(unknown.map, ugGlobal);
  assert.equal(unknown.statsMode, 'underground');
  const locked = pickArenaStatBundle({
    runMode: 'normal',
    heroClass: 'WARRIOR',
    maps: {
      normal: { global: null, byClass: new Map() },
      underground: { global: ugGlobal, byClass: new Map() },
    },
    fallbackWhenUnknown: true,
  });
  assert.equal(locked.map, null);
  assert.equal(locked.statsMode, 'normal');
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
  assert.deepEqual(arenaOfferPreferLive({ cards: 1 }, { cards: 2 }), { cards: 1 });
  assert.deepEqual(arenaOfferPreferLive(undefined, { cards: 2 }), { cards: 2 });
  assert.equal(arenaOfferPreferLive(undefined, undefined), undefined);
});

test('resolveArenaLiveOffer：离开 DRAFT 清空；DRAFT 内允许回放上一帧', () => {
  const live = { cards: 1 };
  assert.deepEqual(
    resolveArenaLiveOffer({
      computed: { cards: 2 },
      liveOffer: live,
      hasMemoryDraft: true,
      scene: 'DRAFT',
    }),
    { cards: 2 },
  );
  assert.deepEqual(
    resolveArenaLiveOffer({ liveOffer: live, hasMemoryDraft: false, scene: 'DRAFT' }),
    live,
  );
  assert.equal(
    resolveArenaLiveOffer({ liveOffer: live, hasMemoryDraft: false, scene: 'HUB' }),
    undefined,
  );
  assert.equal(resolveArenaLiveOffer({ liveOffer: live, hasMemoryDraft: false }), undefined);
  assert.equal(
    resolveArenaLiveOffer({
      computed: { cards: 3 },
      liveOffer: live,
      hasMemoryDraft: true,
      scene: 'DRAFT',
      draftMode: 'ACTIVE_DRAFT_DECK',
    }),
    undefined,
    '做好准备（ACTIVE_DRAFT_DECK）即使 Mono 残留三选一也清空',
  );
  assert.deepEqual(
    resolveArenaLiveOffer({
      computed: { cards: 3 },
      hasMemoryDraft: true,
      scene: 'DRAFT',
      draftMode: 'DRAFTING',
    }),
    { cards: 3 },
  );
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
    {
      name: 'Fireball',
      cost: 4,
      cardClass: 'MAGE',
      classes: undefined,
      type: 'SPELL',
      races: undefined,
    },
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
    [
      'CS2_029',
      { deckWr: 61, deckN: ARENA_MIN_WR_SAMPLE, drawnWr: 40, drawnN: ARENA_MIN_WR_SAMPLE },
    ],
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
  assert.equal(
    cards.every((c) => c.wr == null && !c.recommended),
    true,
  );
  assert.equal(cards[0].name, 'Fireball');
});

test('scoreArenaOffer: overlay 展示小样本，但不推荐压过稳定入组胜率', () => {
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
  assert.equal(cards[0].wr, 100);
  assert.equal(cards[0].lowData, true);
  assert.equal(cards[0].recommended, undefined);
  assert.equal(cards[1].recommended, true);
  assert.equal(cards[1].wrKind, 'deck');
  assert.equal(cards[1].pickRate, 40);
  const withHigh = scoreArenaOffer({
    cardIds: ['EX1_116'],
    pickedCardIds: [],
    stats: new Map([['EX1_116', { deckWr: 60, deckN: 500, pickRate: 40, pickRateHighWins: 55 }]]),
    lookup,
  });
  assert.equal(withHigh[0].pickRateImpact, 15);
  assert.equal(cards[2].wrKind, 'drawn');
  assert.equal(cards.filter((c) => c.recommended).length, 1);
});

test('lookupArenaStat: Firestone getRootCardId 命中 reprint', () => {
  const stats = new Map<string, ArenaCardCloudStat>([['CS2_029', { deckWr: 61, deckN: 200 }]]);
  assert.equal(lookupArenaStat(stats, 'LEG_FB', 'CS2_029')?.deckWr, 61);
  assert.equal(lookupArenaStatForOffer('LEG_FB', stats, null, 'CS2_029').stat?.deckWr, 61);
});

test('arenaDeckAdj: 空卡组不修正；重复第二张轻扣、第三张重扣；同族递进', () => {
  assert.equal(arenaDeckAdj('NEW1_019', lookup('NEW1_019'), [], lookup).adj, 0);
  const second = arenaDeckAdj('CS2_029', lookup('CS2_029'), ['CS2_029'], lookup);
  assert.ok(second.adj < 0);
  assert.ok(second.adj >= -2.5);
  const third = arenaDeckAdj('CS2_029', lookup('CS2_029'), ['CS2_029', 'CORE_CS2_029'], lookup);
  assert.ok(third.adj < second.adj);
  const tribe = arenaDeckAdj(
    'EX1_116',
    lookup('EX1_116'),
    ['DRAGON_A', 'DRAGON_B', 'DRAGON_C'],
    lookup,
  );
  assert.ok(tribe.adj > 0);
  assert.deepEqual(tribe.synergies, ['DRAGON']);
  assert.ok(Math.abs(tribe.adj) <= 2.5);
});

test('scoreArenaOffer: Firestone related 协同进 synergies', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 56, deckN: 200, offeredN: 100 }],
    ['EX1_116', { deckWr: 55, deckN: 200, offeredN: 100 }],
    ['NEW1_019', { deckWr: 54, deckN: 200, offeredN: 100 }],
  ]);
  const cards = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: ['RELATED_SRC'],
    stats,
    lookup,
    relatedIdsOf: (id) => (id === 'RELATED_SRC' ? ['EX1_116'] : []),
  });
  assert.ok(cards[1]?.synergies?.includes('RELATED'));
  assert.equal(cards[0]?.synergies?.includes('RELATED') ?? false, false);
});

test('lookupArenaStatForOffer：职业表有卡不因 drawn<200 回退；缺卡才用 global', () => {
  const mage = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 52, deckN: 180, drawnN: 50, drawnWr: 48 }],
  ]);
  const global = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 58, deckN: 400, drawnN: 300, drawnWr: 55 }],
    ['EX1_116', { deckWr: 57, deckN: 400 }],
  ]);
  assert.equal(lookupArenaStatForOffer('CS2_029', mage, global).usedGlobal, false);
  assert.equal(lookupArenaStatForOffer('CS2_029', mage, global).stat?.deckWr, 52);
  assert.equal(lookupArenaStatForOffer('EX1_116', mage, global).usedGlobal, true);
  assert.equal(lookupArenaStatForOffer('EX1_116', mage, global).stat?.deckWr, 57);
});

test('scoreArenaOffer: Firestone 推荐跟入组胜率；卡组修正只作展示', () => {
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
    classWinrate: 50,
  });
  assert.equal(withTribe[0].recommended, true);
  assert.ok((withTribe[1].deckAdj ?? 0) > 0);
  assert.equal(withTribe[0].deckImpact, 6);
  assert.ok((withTribe[0].projectedDeckScore ?? 0) > 50);
});

test('arenaStatsAsMeta / mergeArenaMetaInto：样本不足不下 wr，合入不丢旧字段', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 62, deckN: 120 }],
    ['EX1_116', { deckWr: 99, deckN: 2 }],
  ]);
  const meta = arenaStatsAsMeta(stats);
  assert.equal(meta.CS2_029?.wr, 62);
  assert.equal(meta.CS2_029?.wrKind, 'deck');
  assert.equal(meta.EX1_116, undefined);
  const merged = mergeArenaMetaInto({ CS2_029: { wr: 10, mullKeep: 70 } }, meta);
  assert.equal(merged?.CS2_029?.wr, 62);
  assert.equal(merged?.CS2_029?.mullKeep, 70);
});

test('scoreArenaPicksSequential：第 2 张看见第 1 张，重复牌扣分且不标推荐', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 60, deckN: 200, offeredN: 100 }],
    ['EX1_116', { deckWr: 58, deckN: 200, offeredN: 100 }],
  ]);
  const rows = scoreArenaPicksSequential({
    picks: [
      { cardId: 'CS2_029', name: 'Fireball' },
      { cardId: 'CS2_029', name: 'Fireball' },
      { cardId: 'EX1_116', name: 'Leeroy' },
    ],
    stats,
    lookup,
  });
  assert.equal(rows.length, 3);
  assert.equal(
    rows.every((r) => r.recommended !== true),
    true,
  );
  assert.equal(rows[0].deckAdj, undefined);
  assert.ok((rows[1].deckAdj ?? 0) < 0);
  assert.equal(rows[1].wr, rows[0].wr);
});

test('arenaLiveDeckCardIds：牌集快照优先于 picks', () => {
  assert.deepEqual(arenaLiveDeckCardIds(undefined), []);
  assert.deepEqual(
    arenaLiveDeckCardIds({ picks: [{ cardId: 'A' }], deck: [{ cardId: 'B', count: 2 }] }),
    ['B', 'B'],
  );
  assert.deepEqual(arenaLiveDeckCardIds({ picks: [{ cardId: 'A' }, { cardId: 'C' }] }), ['A', 'C']);
});

test('arenaHeroCardClass / arenaClassContext：卡库优先，HERO_08 兜底', () => {
  assert.equal(arenaHeroCardClass('HERO_08'), 'MAGE');
  assert.equal(arenaHeroCardClass('HERO_11a'), 'DEATHKNIGHT');
  assert.equal(
    arenaHeroCardClass('HERO_08', () => 'PRIEST'),
    'PRIEST',
  );
  assert.equal(arenaClassContext('MAGE'), 'mage');
  assert.equal(arenaClassContext('demon hunter'), 'demonhunter');
  assert.equal(arenaClassContext('NEUTRAL'), undefined);
});

test('arenaStatIdKeys：与 cardIdLookupKeys 同口径，另补上游混写的 Core_ 变体（D9）', () => {
  assert.ok(arenaStatIdKeys('CORE_CS2_029').includes('CS2_029'));
  assert.ok(arenaStatIdKeys('CS2_029').includes('CORE_CS2_029'));
  // 通用多键口径全部覆盖：不得因为改走单源实现而漏掉任何一个键
  for (const key of cardIdLookupKeys('CS2_029')) {
    assert.ok(arenaStatIdKeys('CS2_029').includes(key), key);
  }
  assert.ok(arenaStatIdKeys('CS2_029').includes('Core_CS2_029'), '竞技场专属的 Core_ 变体');
  // 通用口径不该被这个竞技场特例污染
  assert.equal(cardIdLookupKeys('CS2_029').includes('Core_CS2_029'), false);
  assert.deepEqual(arenaStatIdKeys('   '), [], '空白 id 直接返回空');
  assert.ok(arenaStatIdKeys(' CS2_029 ').includes('CS2_029'), '两端空白先 trim');
});

test('pickArenaStatBundle：职业分表优先，缺表回退 global', () => {
  const global = new Map([['A', { wr: 1 }]]);
  const mage = new Map([['A', { wr: 2 }]]);
  const byClass = new Map([['mage', mage]]);
  const maps = {
    normal: { global, byClass },
    underground: { global: null, byClass: new Map() },
  };
  const classHit = pickArenaStatBundle({ runMode: 'normal', heroClass: 'MAGE', maps });
  assert.equal(classHit.map, mage);
  assert.equal(classHit.statsContext, 'mage');
  const fallback = pickArenaStatBundle({ runMode: 'normal', heroClass: 'WARRIOR', maps });
  assert.equal(fallback.map, global);
  assert.equal(fallback.statsContext, 'global');
});

test('scoreArenaOffer：职业分表可改变推荐；平分看样本', () => {
  const global = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 58, deckN: 200 }],
    ['EX1_116', { deckWr: 57, deckN: 200 }],
    ['NEW1_019', { deckWr: 50, deckN: 200 }],
  ]);
  const mage = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 52, deckN: 180 }],
    ['EX1_116', { deckWr: 59, deckN: 180 }],
    ['NEW1_019', { deckWr: 50, deckN: 180 }],
  ]);
  const g = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats: global,
    lookup,
  });
  assert.equal(g[0].recommended, true);
  const m = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats: mage,
    lookup,
  });
  assert.equal(m[1].recommended, true);
  assert.equal(arenaCurveBin(0), 0);
  assert.equal(arenaCurveBin(2), 1);
  assert.equal(arenaCurveBin(7), 6);
});

test('scoreArenaOffer：推荐看 impact/胜率，deck 口径不能靠 wrKind 压过更高的 drawn 口径（A-15）', () => {
  const stats = new Map<string, ArenaCardCloudStat>([
    ['CS2_029', { deckWr: 45, deckN: 500, offeredN: 100 }],
    ['EX1_116', { drawnWr: 70, drawnN: 1000, offeredN: 100 }],
    ['NEW1_019', { deckWr: 40, deckN: 500, offeredN: 100 }],
  ]);
  const cards = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116', 'NEW1_019'],
    pickedCardIds: [],
    stats,
    lookup,
  });
  assert.equal(cards[0].wrKind, 'deck');
  assert.equal(cards[1].wrKind, 'drawn');
  assert.equal(cards[1].recommended, true, 'drawn 70% 必须压过 deck 45%');
  assert.equal(cards.filter((c) => c.recommended).length, 1);
  // 同分时 deck 口径仍优先
  const tie = scoreArenaOffer({
    cardIds: ['CS2_029', 'EX1_116'],
    pickedCardIds: [],
    stats: new Map<string, ArenaCardCloudStat>([
      ['CS2_029', { drawnWr: 60, drawnN: 500, offeredN: 100 }],
      ['EX1_116', { deckWr: 60, deckN: 500, offeredN: 100 }],
    ]),
    lookup,
  });
  assert.equal(tie[1].recommended, true);
});
