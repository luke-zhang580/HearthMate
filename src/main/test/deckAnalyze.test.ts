import test from 'node:test';
import assert from 'node:assert/strict';
import { CardsDb, CardData } from '../cards';
import { analyzeDeck, manaCurveBucket, picksToCurve } from '../deckAnalysis';
import { DeckDefinition } from '../deckstring';

function fakeDb(cards: CardData[]): CardsDb {
  const db = new CardsDb('/tmp/hm-deck-analyze-test');
  db.loadFromArray(cards);
  return db;
}

test('analyzeDeck: 曲线 / 类型 / 尘 / 符文', () => {
  const db = fakeDb([
    {
      id: 'MIN_1',
      dbfId: 1,
      name: '一费随从',
      cost: 1,
      type: 'MINION',
      rarity: 'COMMON',
      set: 'EXPERT1',
    },
    {
      id: 'SPL_7',
      dbfId: 2,
      name: '七费法术',
      cost: 7,
      type: 'SPELL',
      rarity: 'RARE',
      set: 'EXPERT1',
    },
    {
      id: 'WEP_3',
      dbfId: 3,
      name: '三费武器',
      cost: 3,
      type: 'WEAPON',
      rarity: 'EPIC',
      set: 'EXPERT1',
    },
    {
      id: 'LOC_4',
      dbfId: 4,
      name: '四费地标',
      cost: 4,
      type: 'LOCATION',
      rarity: 'COMMON',
      set: 'EXPERT1',
    },
    {
      id: 'CORE_LEG',
      dbfId: 5,
      name: '核心传说',
      cost: 5,
      type: 'MINION',
      rarity: 'LEGENDARY',
      set: 'CORE',
    },
    {
      id: 'DK_B2',
      dbfId: 6,
      name: '血2卡',
      cost: 2,
      type: 'SPELL',
      rarity: 'COMMON',
      set: 'EXPERT1',
      runeCost: { blood: 2, frost: 0, unholy: 0 },
    },
    {
      id: 'DK_F1U1',
      dbfId: 7,
      name: '霜1邪1',
      cost: 8,
      type: 'MINION',
      rarity: 'LEGENDARY',
      set: 'EXPERT1',
      runeCost: { blood: 0, frost: 1, unholy: 1 },
    },
    {
      id: 'DK_U2',
      dbfId: 8,
      name: '邪2卡',
      cost: 0,
      type: 'SPELL',
      rarity: 'RARE',
      set: 'EXPERT1',
      runeCost: { blood: 1, frost: 0, unholy: 2 },
    },
  ]);

  const def: DeckDefinition = {
    format: 2,
    heroes: [0],
    cards: [
      [1, 2], // 1费随从 ×2 → COMMON 40*2
      [2, 1], // 7费法术 ×1 → RARE 100；曲线桶7
      [3, 1], // 武器 EPIC 400
      [4, 1], // 地标 COMMON 40
      [5, 1], // CORE 传说 → 0 尘
      [6, 1], // 血2
      [7, 1], // 霜1邪1；8费→桶7
      [8, 2], // 邪2；血1；0费 ×2 → RARE 100*2
    ],
    sideboards: [],
  };

  const a = analyzeDeck(def, db);

  // 曲线：0费=2, 1费=2, 2费=1, 3费=1, 4费=1, 5费=1, 6费=0, 7+=1+1=2
  assert.deepEqual(a.curve, [2, 2, 1, 1, 1, 1, 0, 2]);

  assert.equal(a.types.minion, 2 + 1 + 1); // MIN_1×2 + CORE + DK_F1U1
  assert.equal(a.types.spell, 1 + 1 + 2); // SPL_7 + DK_B2 + DK_U2×2
  assert.equal(a.types.weapon, 1);
  assert.equal(a.types.location, 1);

  assert.equal(a.rarity.common, 2 + 1 + 1); // MIN_1×2 + LOC + DK_B2
  assert.equal(a.rarity.rare, 1 + 2); // SPL_7 + DK_U2×2
  assert.equal(a.rarity.epic, 1);
  assert.equal(a.rarity.legendary, 1 + 1); // CORE + DK_F1U1（仍计入稀有度）

  // 尘：40*2 + 100 + 400 + 40 + 0 + 40 + 1600 + 100*2 = 80+100+400+40+40+1600+200 = 2460
  assert.equal(a.dust, 2460);

  // 符文：各系取最大值 → 血2 / 霜1 / 邪2
  assert.deepEqual(a.runes, { blood: 2, frost: 1, unholy: 2 });
});

test('analyzeDeck: 备牌区计入曲线/类型/尘/符文', () => {
  const db = fakeDb([
    {
      id: 'MAIN_1',
      dbfId: 1,
      name: '一费随从',
      cost: 1,
      type: 'MINION',
      rarity: 'COMMON',
      set: 'EXPERT1',
    },
    {
      id: 'SB_WEP',
      dbfId: 3,
      name: '三费武器',
      cost: 3,
      type: 'WEAPON',
      rarity: 'EPIC',
      set: 'EXPERT1',
    },
    {
      id: 'SB_DK',
      dbfId: 6,
      name: '血2卡',
      cost: 2,
      type: 'SPELL',
      rarity: 'COMMON',
      set: 'EXPERT1',
      runeCost: { blood: 2, frost: 0, unholy: 0 },
    },
  ]);

  const def: DeckDefinition = {
    format: 2,
    heroes: [0],
    cards: [[1, 2]],
    sideboards: [
      { card: 3, owner: 1, count: 1 },
      { card: 6, owner: 1, count: 1 },
    ],
  };

  const a = analyzeDeck(def, db);
  // 曲线：主卡组 1 费 ×2；备牌区 2 费 ×1、3 费 ×1
  assert.deepEqual(a.curve, [0, 2, 1, 1, 0, 0, 0, 0]);
  assert.equal(manaCurveBucket(7), 7);
  assert.equal(manaCurveBucket(12), 7);
  assert.equal(manaCurveBucket(-1), 0);
  assert.deepEqual(
    picksToCurve([{ cost: 0 }, { cost: 1 }, { cost: 7 }, { cost: 8 }]),
    [1, 1, 0, 0, 0, 0, 0, 2],
  );
  assert.equal(a.types.minion, 2);
  assert.equal(a.types.spell, 1);
  assert.equal(a.types.weapon, 1);
  assert.equal(a.rarity.common, 3);
  assert.equal(a.rarity.epic, 1);
  // 尘：40×2 + 400 + 40 = 520（备牌区的卡同样要合成）
  assert.equal(a.dust, 520);
  // 符文限制对备牌区同样生效
  assert.deepEqual(a.runes, { blood: 2, frost: 0, unholy: 0 });
});

test('analyzeDeck: 空卡组与未知卡', () => {
  const db = fakeDb([]);
  const empty = analyzeDeck({ format: 1, heroes: [], cards: [], sideboards: [] }, db);
  assert.deepEqual(empty.curve, [0, 0, 0, 0, 0, 0, 0, 0]);
  assert.equal(empty.dust, 0);
  assert.deepEqual(empty.runes, { blood: 0, frost: 0, unholy: 0 });

  const unknown = analyzeDeck({ format: 1, heroes: [], cards: [[99999, 3]], sideboards: [] }, db);
  // D-25：卡牌库查不到的 dbfId 不再按 0 费入桶（会把未知卡画成 0 费柱），只计 unknownCards
  assert.deepEqual(unknown.curve, [0, 0, 0, 0, 0, 0, 0, 0]);
  assert.equal(unknown.unknownCards, 3);
  assert.equal(unknown.dust, 0);
  assert.equal(unknown.types.minion, 0);
  assert.equal(empty.unknownCards, 0);
  assert.equal(empty.sideboard, undefined, '无备牌区时不带 sideboard 字段');
});

test('analyzeDeck: 备牌区单列、EVENT 免尘（D-25）', () => {
  const db = fakeDb([
    { dbfId: 1, id: 'A', name: 'A', cost: 3, type: 'MINION', rarity: 'RARE', set: 'EMERALD' },
    { dbfId: 2, id: 'B', name: 'B', cost: 8, type: 'SPELL', rarity: 'EPIC', set: 'EMERALD' },
    { dbfId: 3, id: 'C', name: 'C', cost: 1, type: 'MINION', rarity: 'LEGENDARY', set: 'EVENT' },
  ]);
  const a = analyzeDeck(
    {
      format: 2,
      heroes: [7],
      cards: [[1, 2]],
      sideboards: [
        { card: 2, owner: 1, count: 1 },
        { card: 3, owner: 1, count: 1 },
      ],
    },
    db,
  );
  // 合计口径不变：组这套牌同样要合成备牌区
  assert.deepEqual(a.curve, [0, 1, 0, 2, 0, 0, 0, 1]);
  assert.equal(a.dust, 100 * 2 + 400);
  assert.equal(a.unknownCards, 0);
  // 备牌区单列，UI 可区分显示
  assert.equal(a.sideboard?.cards, 2);
  assert.deepEqual(a.sideboard?.curve, [0, 1, 0, 0, 0, 0, 0, 1]);
  assert.equal(a.sideboard?.dust, 400, 'EVENT 传说不可合成，计 0 尘');
});
