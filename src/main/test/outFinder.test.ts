import test from 'node:test';
import assert from 'node:assert/strict';
import { CardsDb, type CardData } from '../cards';
import { cardMatchesGenPool, GENPOOL_RULES, genPoolOf } from '../hs/outFinder';
import {
  DRAW_POOL_RULES,
  POOL_RULES,
  drawPoolOf,
  hasDeclaredPoolRule,
  poolKindOf,
} from '../hs/poolRules';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { fullEntity, G, gameHeader, P } from './fixtures/powerLog';
import { makeCode } from './fixtures/deckstring';
import { cardsDb } from './fixtures/cards';

function playFromHand(id: number, cardId: string, name: string): string[] {
  return [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=PLAY `,
    ),
    P('BLOCK_END'),
  ];
}

function playOppFromHand(id: number, cardId: string, name: string, cardType = 'SPELL'): string[] {
  return [
    ...fullEntity(id, cardId, 'HAND', 2, cardType),
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] tag=ZONE value=PLAY `,
    ),
    P('BLOCK_END'),
  ];
}

function toOppTurn(turn: number): string[] {
  return [
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn}`),
  ];
}

function toMyTurn(turn: number): string[] {
  return [
    P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn}`),
  ];
}

function header(heroId: string, formatType: string, gameType = 'GT_RANKED'): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, heroId, 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
    G('BuildNumber=248348'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    G(`GameType=${gameType}`),
    G(`FormatType=${formatType}`),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function card(partial: CardData): CardData {
  return partial;
}

function makeCards(): CardData[] {
  return [
    card({ id: 'HERO_04', dbfId: 930, name: 'Valeera', cost: 0, type: 'HERO', cardClass: 'ROGUE' }),
    card({ id: 'HERO_05', dbfId: 671, name: 'Uther', cost: 0, type: 'HERO', cardClass: 'PALADIN' }),
    card({ id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' }),
    card({
      id: 'HERO_10',
      dbfId: 56550,
      name: 'Illidan',
      cost: 0,
      type: 'HERO',
      cardClass: 'DEMONHUNTER',
    }),
    card({
      id: 'UNG_072',
      dbfId: 41243,
      name: 'Stonehill Defender',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'UNGORO',
      mechanics: ['TAUNT', 'BATTLECRY'],
    }),
    card({
      id: 'CORE_UNG_072',
      dbfId: 112923,
      name: 'Stonehill Defender',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      mechanics: ['TAUNT', 'BATTLECRY'],
    }),
    card({
      id: 'CFM_940',
      dbfId: 40839,
      name: 'I Know a Guy',
      cost: 1,
      type: 'SPELL',
      cardClass: 'WARRIOR',
      collectible: true,
      set: 'GANGS',
    }),
    card({
      id: 'UNG_941',
      dbfId: 41410,
      name: 'Primordial Glyph',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      set: 'UNGORO',
    }),
    card({
      id: 'CS2_121',
      dbfId: 41,
      name: '霜狼步兵',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      mechanics: ['TAUNT'],
      attack: 2,
      health: 3,
    }),
    card({
      id: 'EX1_390',
      dbfId: 45,
      name: '牛头人战士',
      cost: 3,
      type: 'MINION',
      cardClass: 'WARRIOR',
      collectible: true,
      set: 'EXPERT1',
      mechanics: ['TAUNT'],
    }),
    card({
      id: 'CS2_120',
      dbfId: 46,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'NEW1_020',
      dbfId: 47,
      name: '狂野炎术师',
      cost: 2,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      set: 'EXPERT1',
      mechanics: ['TAUNT'],
    }),
    card({
      id: 'LOOT_383',
      dbfId: 48,
      name: '退环境嘲讽',
      cost: 4,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'LOOTAPALOOZA',
      mechanics: ['TAUNT'],
    }),
    card({
      id: 'CS2_023',
      dbfId: 49,
      name: '奥术智慧',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'EX1_277',
      dbfId: 564,
      name: '奥术飞弹',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'NEU_1SP',
      dbfId: 565,
      name: '中立一费法术',
      cost: 1,
      type: 'SPELL',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'FEL_SP',
      dbfId: 830,
      name: '邪能法术',
      cost: 2,
      type: 'SPELL',
      cardClass: 'DEMONHUNTER',
      collectible: true,
      set: 'CORE',
      spellSchool: 'FEL',
    }),
    card({
      id: 'BIG_SP',
      dbfId: 831,
      name: '高费法术',
      cost: 7,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: false,
      set: 'CORE',
    }),
    card({
      id: 'DRAENEI_A',
      dbfId: 832,
      name: '德莱尼随从',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: false,
      set: 'CORE',
      races: ['DRAENEI'],
      attack: 3,
      health: 3,
    }),
    card({
      id: 'HOLY_SP',
      dbfId: 9001,
      name: '神圣法术',
      cost: 1,
      type: 'SPELL',
      cardClass: 'PALADIN',
      collectible: false,
      set: 'CORE',
      spellSchool: 'HOLY',
    }),
    card({
      id: 'ATK5_H',
      dbfId: 9003,
      name: '五攻随从',
      cost: 5,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: false,
      set: 'CORE',
      attack: 5,
      health: 5,
    }),
    card({
      id: 'BC_MIN2',
      dbfId: 9002,
      name: '第二战吼',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: false,
      set: 'CORE',
      mechanics: ['BATTLECRY'],
      attack: 2,
      health: 2,
    }),
    card({
      id: 'PAL_ATK2',
      dbfId: 833,
      name: '圣骑士2攻',
      cost: 2,
      type: 'MINION',
      cardClass: 'PALADIN',
      collectible: false,
      set: 'CORE',
      attack: 2,
      health: 3,
    }),
    card({
      id: 'PAL_ATK3',
      dbfId: 834,
      name: '圣骑士3攻',
      cost: 3,
      type: 'MINION',
      cardClass: 'PALADIN',
      collectible: false,
      set: 'CORE',
      attack: 3,
      health: 3,
    }),
    card({
      id: 'PAL_ATK4',
      dbfId: 835,
      name: '圣骑士4攻',
      cost: 4,
      type: 'MINION',
      cardClass: 'PALADIN',
      collectible: false,
      set: 'CORE',
      attack: 4,
      health: 4,
    }),
    card({
      id: 'ROG_ATK2',
      dbfId: 836,
      name: '潜行者2攻',
      cost: 2,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: false,
      set: 'CORE',
      attack: 2,
      health: 2,
    }),
    card({
      id: 'CS2_074',
      dbfId: 50,
      name: '致命药膏',
      cost: 1,
      type: 'SPELL',
      cardClass: 'ROGUE',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'UNG_941t',
      dbfId: 51,
      name: 'Glyph Token',
      cost: 0,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: false,
      set: 'UNGORO',
    }),
    card({
      id: 'CATA_556',
      dbfId: 122933,
      name: 'Carrier Whelp',
      cost: 1,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CATACLYSM',
      races: ['DRAGON'],
    }),
    card({
      id: 'CATA_DRAGON_2',
      dbfId: 122934,
      name: 'Small Dragon',
      cost: 2,
      type: 'MINION',
      cardClass: 'WARRIOR',
      collectible: true,
      set: 'CATACLYSM',
      races: ['DRAGON'],
    }),
    card({
      id: 'CATA_DRAGON_4',
      dbfId: 122935,
      name: 'Large Dragon',
      cost: 4,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CATACLYSM',
      races: ['DRAGON'],
    }),
    card({
      id: 'DR_MIN',
      dbfId: 801,
      name: '亡语随从',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      mechanics: ['DEATHRATTLE'],
    }),
    card({
      id: 'DR_SP',
      dbfId: 802,
      name: '亡语法术',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      set: 'CORE',
      mechanics: ['DEATHRATTLE'],
    }),
    card({
      id: 'OC_A',
      dbfId: 803,
      name: '流放牌',
      cost: 1,
      type: 'SPELL',
      cardClass: 'DEMONHUNTER',
      collectible: true,
      set: 'CORE',
      mechanics: ['OUTCAST'],
    }),
    card({
      id: 'DEM_A',
      dbfId: 804,
      name: '恶魔随从',
      cost: 2,
      type: 'MINION',
      cardClass: 'WARLOCK',
      collectible: true,
      set: 'CORE',
      races: ['DEMON'],
      attack: 3,
      health: 1,
    }),
    card({
      id: 'UNDEAD_A',
      dbfId: 820,
      name: '亡灵随从',
      cost: 3,
      type: 'MINION',
      cardClass: 'DEATHKNIGHT',
      collectible: true,
      set: 'CORE',
      races: ['UNDEAD'],
    }),
    card({
      id: 'RUSH_A',
      dbfId: 805,
      name: '突袭随从',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      mechanics: ['RUSH'],
    }),
    card({
      id: 'SP_A',
      dbfId: 806,
      name: '法伤随从',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      mechanics: ['SPELLPOWER'],
    }),
    card({
      id: 'BEAST_H',
      dbfId: 807,
      name: '猎人野兽',
      cost: 1,
      type: 'MINION',
      cardClass: 'HUNTER',
      collectible: true,
      set: 'CORE',
      races: ['BEAST'],
    }),
    card({
      id: 'BEAST_M',
      dbfId: 808,
      name: '法师野兽',
      cost: 2,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      set: 'CORE',
      races: ['BEAST'],
    }),
    card({
      id: 'BEAST_N',
      dbfId: 809,
      name: '中立野兽',
      cost: 1,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'CORE',
      races: ['BEAST'],
      attack: 1,
      health: 2,
    }),
    card({
      id: 'SEC_R',
      dbfId: 810,
      name: '潜行者奥秘',
      cost: 2,
      type: 'SPELL',
      cardClass: 'ROGUE',
      collectible: true,
      set: 'CORE',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'WEAP_R',
      dbfId: 811,
      name: '潜行者武器',
      cost: 3,
      type: 'WEAPON',
      cardClass: 'ROGUE',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'WEAP_M',
      dbfId: 812,
      name: '法师武器',
      cost: 3,
      type: 'WEAPON',
      cardClass: 'MAGE',
      collectible: true,
      set: 'CORE',
    }),
    card({
      id: 'WAR_DR',
      dbfId: 813,
      name: '战士亡语',
      cost: 2,
      type: 'MINION',
      cardClass: 'WARRIOR',
      collectible: true,
      set: 'CORE',
      mechanics: ['DEATHRATTLE'],
    }),
    card({
      id: 'AV_113',
      dbfId: 67803,
      name: 'Beaststalker Tavish',
      cost: 6,
      type: 'HERO',
      cardClass: 'HUNTER',
      collectible: true,
      set: 'ALTERAC_VALLEY',
    }),
    card({
      id: 'AV_113t1',
      dbfId: 67804,
      name: 'Improved Explosive Trap',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'AV_113t2',
      dbfId: 67805,
      name: 'Improved Freezing Trap',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'AV_113t3',
      dbfId: 67808,
      name: 'Improved Snake Trap',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'AV_113t7',
      dbfId: 70207,
      name: 'Improved Pack Tactics',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'AV_113t8',
      dbfId: 70208,
      name: 'Improved Open the Cages',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'AV_113t9',
      dbfId: 71468,
      name: 'Improved Ice Trap',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'ALTERAC_VALLEY',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'MAW_010t',
      dbfId: 79785,
      name: 'Improved Motion Denied',
      cost: 2,
      type: 'SPELL',
      cardClass: 'HUNTER',
      collectible: false,
      set: 'MAW',
      mechanics: ['SECRET'],
    }),
    card({
      id: 'TIME_850',
      dbfId: 121850,
      name: "Lo'Gosh, Blood Fighter",
      cost: 5,
      type: 'MINION',
      cardClass: 'WARRIOR',
      collectible: true,
      set: 'TIME_TRAVEL',
    }),
    card({
      id: 'TIME_850t',
      dbfId: 121851,
      name: 'Broll, Blood Fighter',
      cost: 5,
      type: 'MINION',
      cardClass: 'WARRIOR',
      collectible: false,
      set: 'TIME_TRAVEL',
    }),
    card({
      id: 'TIME_850t1',
      dbfId: 121852,
      name: 'Valeera, Blood Fighter',
      cost: 5,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: false,
      set: 'TIME_TRAVEL',
    }),
  ];
}

function makeDb(): CardsDb {
  return cardsDb(makeCards());
}

test('GENPOOL_RULES: HSJSON 批量生成表覆盖已核实查询卡', () => {
  assert.ok(Object.keys(GENPOOL_RULES).length >= 300);
  assert.equal(GENPOOL_RULES['UNG_072']?.mechanic, 'TAUNT');
  assert.equal(GENPOOL_RULES['CFM_940']?.mechanic, 'TAUNT');
  assert.equal(GENPOOL_RULES['WON_350']?.mechanic, 'TAUNT');
  assert.equal(GENPOOL_RULES['UNG_941']?.type, 'SPELL');
  assert.equal(GENPOOL_RULES['LOE_029']?.cost, 3);
  assert.equal(GENPOOL_RULES['LOE_023']?.cost, 1);
  assert.equal(GENPOOL_RULES['WON_096']?.cost, 1);
  assert.equal(GENPOOL_RULES['ULD_188']?.cost, 4);
  assert.equal(GENPOOL_RULES['LOE_006']?.mechanic, 'DEATHRATTLE');
  assert.equal(GENPOOL_RULES['CATA_556']?.maxCost, 3);
  assert.equal(GENPOOL_RULES['SCH_160']?.classOnly, true);
  assert.equal(GENPOOL_RULES['OG_072']?.mechanic, 'DEATHRATTLE');
  assert.equal(GENPOOL_RULES['SCH_300']?.type, 'MINION');
  assert.equal(GENPOOL_RULES['SCH_300']?.mechanic, 'DEATHRATTLE');
  assert.equal(GENPOOL_RULES['SCH_300']?.anyClass, undefined);
  assert.equal(GENPOOL_RULES['SCH_158']?.race, 'DEMON');
  assert.equal(GENPOOL_RULES['YOP_001']?.anyClass, undefined);
  assert.equal(GENPOOL_RULES['SCH_233']?.anyClass, undefined);
  assert.equal(GENPOOL_RULES['SCH_237']?.mechanic, 'RUSH');
  assert.equal(GENPOOL_RULES['SCH_270']?.mechanic, 'SPELLPOWER');
  assert.equal(GENPOOL_RULES['YOP_001']?.mechanic, 'OUTCAST');
  assert.equal(GENPOOL_RULES['UNG_912']?.anyClass, true);
  assert.equal(GENPOOL_RULES['UNG_854']?.minCost, 8);
  assert.equal(GENPOOL_RULES['UNG_854']?.type, 'MINION');
  assert.equal(GENPOOL_RULES['UNG_854']?.anyClass, undefined);
  assert.deepEqual(GENPOOL_RULES['CFM_321']?.poolClasses, ['HUNTER', 'PALADIN', 'WARRIOR']);
  assert.deepEqual(genPoolOf('WON_331'), GENPOOL_RULES['CFM_321']);
  assert.deepEqual(genPoolOf('CORE_WON_331'), GENPOOL_RULES['CFM_321']);
  assert.deepEqual(GENPOOL_RULES['CFM_649']?.poolClasses, ['MAGE', 'PRIEST', 'WARLOCK']);
  assert.deepEqual(genPoolOf('WON_130'), GENPOOL_RULES['CFM_649']);
  assert.deepEqual(GENPOOL_RULES['CFM_852']?.poolClasses, ['DRUID', 'ROGUE', 'SHAMAN']);
  assert.deepEqual(genPoolOf('WON_332'), GENPOOL_RULES['CFM_852']);
  assert.deepEqual(genPoolOf('CORE_YOP_001'), GENPOOL_RULES['YOP_001']);
  assert.deepEqual(genPoolOf('CORE_SCH_158'), GENPOOL_RULES['SCH_158']);
  assert.deepEqual(genPoolOf('CORE_UNG_072'), GENPOOL_RULES['UNG_072']);
  assert.deepEqual(genPoolOf('Core_UNG_072'), GENPOOL_RULES['UNG_072']);
  assert.deepEqual(genPoolOf('CORE_WON_350'), GENPOOL_RULES['CFM_940']);
  assert.equal(genPoolOf('LOOT_211'), undefined);
  assert.equal(GENPOOL_RULES['BAR_037']?.source, 'deck');
  assert.equal(GENPOOL_RULES['AV_264']?.source, 'hand');
  assert.equal(GENPOOL_RULES['AV_333']?.source, 'died');
  assert.equal(GENPOOL_RULES['BAR_081']?.source, 'oppDeck');
  assert.equal(GENPOOL_RULES['AT_033']?.source, 'oppClass');
  assert.equal(GENPOOL_RULES['AV_710']?.excludePlayerClass, true);
  assert.equal(GENPOOL_RULES['LOE_115']?.branches?.length, 2);
  assert.equal(GENPOOL_RULES['BAR_030']?.any?.length, 3);
});

test('cardMatchesGenPool: 缺职业不猜；无 cardClass 不进池', () => {
  const taunt = { type: 'MINION' as const, cost: 2, mechanics: ['TAUNT'], cardClass: 'NEUTRAL' };
  assert.equal(cardMatchesGenPool(taunt, { type: 'MINION', mechanic: 'TAUNT' }), false);
  assert.equal(cardMatchesGenPool(taunt, { type: 'MINION', mechanic: 'TAUNT' }, 'ROGUE'), true);
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 2, mechanics: ['TAUNT'] },
      { type: 'MINION', mechanic: 'TAUNT' },
      'ROGUE',
    ),
    false,
  );
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 2, mechanics: ['TAUNT'], cardClass: 'MAGE' },
      { type: 'MINION', mechanic: 'TAUNT' },
      'ROGUE',
    ),
    false,
  );
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 2, mechanics: ['TAUNT'], cardClass: 'MAGE' },
      { type: 'MINION', mechanic: 'TAUNT', anyClass: true },
      'ROGUE',
    ),
    true,
  );
});

test('cardMatchesGenPool: 多职业 classes 优先于兼容 cardClass', () => {
  const multi = {
    type: 'MINION',
    cost: 2,
    mechanics: ['TAUNT'],
    cardClass: 'NEUTRAL',
    classes: ['HUNTER', 'PALADIN'],
  };
  const filter = { type: 'MINION', mechanic: 'TAUNT' } as const;
  assert.equal(cardMatchesGenPool(multi, filter, 'HUNTER'), true);
  assert.equal(cardMatchesGenPool(multi, filter, 'PALADIN'), true);
  assert.equal(cardMatchesGenPool(multi, filter, 'DRUID'), false);
});

test('cardMatchesGenPool: classOnly 不含中立；rarity / cost 精确匹配', () => {
  const mageSpell = { type: 'SPELL' as const, cost: 1, cardClass: 'MAGE' };
  const neuSpell = { type: 'SPELL' as const, cost: 1, cardClass: 'NEUTRAL' };
  const filter = { type: 'SPELL' as const, cost: 1, classOnly: true };
  assert.equal(cardMatchesGenPool(mageSpell, filter, 'MAGE'), true);
  assert.equal(cardMatchesGenPool(neuSpell, filter, 'MAGE'), false);
  assert.equal(cardMatchesGenPool(mageSpell, filter), false);
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 3, cardClass: 'NEUTRAL', rarity: 'LEGENDARY' },
      { type: 'MINION', rarity: 'LEGENDARY', anyClass: true },
    ),
    true,
  );
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 3, cardClass: 'NEUTRAL', rarity: 'RARE' },
      { type: 'MINION', rarity: 'LEGENDARY', anyClass: true },
    ),
    false,
  );
  assert.equal(
    cardMatchesGenPool({ type: 'SPELL', cost: 3, cardClass: 'MAGE' }, { cost: 3 }, 'MAGE'),
    true,
  );
  assert.equal(
    cardMatchesGenPool({ type: 'SPELL', cost: 2, cardClass: 'MAGE' }, { cost: 3 }, 'MAGE'),
    false,
  );
  const amber = { type: 'MINION' as const, minCost: 8 };
  assert.equal(
    cardMatchesGenPool({ type: 'MINION', cost: 8, cardClass: 'NEUTRAL' }, amber, 'PRIEST'),
    true,
  );
  assert.equal(
    cardMatchesGenPool({ type: 'MINION', cost: 7, cardClass: 'NEUTRAL' }, amber, 'PRIEST'),
    false,
  );
  assert.equal(
    cardMatchesGenPool({ type: 'MINION', cost: 8, cardClass: 'MAGE' }, amber, 'PRIEST'),
    false,
  );
});

test('cardMatchesGenPool: poolClasses 固定三职业且不含中立/英雄', () => {
  const filter = {
    types: ['MINION', 'SPELL', 'WEAPON'],
    poolClasses: ['HUNTER', 'PALADIN', 'WARRIOR'],
  } as const;
  assert.equal(cardMatchesGenPool({ type: 'MINION', cost: 2, cardClass: 'HUNTER' }, filter), true);
  assert.equal(cardMatchesGenPool({ type: 'SPELL', cost: 1, cardClass: 'WARRIOR' }, filter), true);
  assert.equal(cardMatchesGenPool({ type: 'WEAPON', cost: 3, cardClass: 'PALADIN' }, filter), true);
  assert.equal(cardMatchesGenPool({ type: 'HERO', cost: 0, cardClass: 'WARRIOR' }, filter), false);
  assert.equal(cardMatchesGenPool({ type: 'MINION', cost: 2, cardClass: 'MAGE' }, filter), false);
  assert.equal(
    cardMatchesGenPool({ type: 'MINION', cost: 2, cardClass: 'NEUTRAL' }, filter),
    false,
  );
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 2, cardClass: 'NEUTRAL', classes: ['HUNTER', 'PALADIN', 'WARRIOR'] },
      filter,
    ),
    true,
  );
  assert.equal(
    cardMatchesGenPool(
      { type: 'MINION', cost: 2, cardClass: 'NEUTRAL', classes: ['MAGE', 'PRIEST', 'WARLOCK'] },
      filter,
    ),
    false,
  );
});

test('genpool: 职业未解析时不猜测', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.dynamicRelated('UNG_072'), null);
});

test('genpool: Stonehill 标准池仅职业+中立嘲讽，排除退环境与非法术', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const dyn = tracker.dynamicRelated('CORE_UNG_072');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((c) => c.id).sort();
  assert.deepEqual(ids, ['CS2_121']);
  assert.ok(!ids.includes('EX1_390'), '他职业嘲讽不得进入默认 Discover 池');
  assert.ok(!ids.includes('NEW1_020'));
  assert.ok(!ids.includes('LOOT_383'), '标准不得含退环境系列');
  assert.ok(!ids.includes('CS2_120'), '无嘲讽不得进入');
  assert.ok(!ids.includes('UNG_072') && !ids.includes('CORE_UNG_072'), 'Discover 不含来源自身');
});

test('genpool: 狂野与竞技场 Discover 均含 Wild，且不依赖 build 门禁', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_WILD'), false);
  const wild = tracker.dynamicRelated('UNG_072')?.cards.map((c) => c.id) ?? [];
  assert.ok(wild.includes('LOOT_383'));
  assert.ok(!wild.includes('CORE_UNG_072'), '狂野 Discover 同样不含来源自身');

  const arena = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  arena.feedPower(header('HERO_04', 'FT_STANDARD', 'GT_ARENA'), false);
  const arenaIds = arena.dynamicRelated('CFM_940')?.cards.map((c) => c.id) ?? [];
  assert.ok(arenaIds.includes('CS2_121'), '竞技场应包含当前 CORE 卡');
  assert.ok(arenaIds.includes('LOOT_383'), '竞技场 Discover 按官方规则包含 Wild 卡');

  const unknownBuild = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  unknownBuild.feedPower(
    header('HERO_04', 'FT_STANDARD', 'GT_ARENA').filter((line) => !line.includes('BuildNumber=')),
    false,
  );
  assert.ok(
    unknownBuild.dynamicRelated('CFM_940')?.cards.some((card) => card.id === 'LOOT_383'),
    'Discover 规则不应因缺失客户端 build 而把候选全部关闭',
  );
});

test('genpool: Glyph 只含本职业+中立法术，排除不可收藏 token', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_08', 'FT_STANDARD'), false);
  const dyn = tracker.dynamicRelated('UNG_941');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((c) => c.id).sort();
  assert.deepEqual(ids, ['CS2_023', 'DR_SP', 'EX1_277', 'NEU_1SP'].sort());
  assert.ok(!ids.includes('CS2_074'));
  assert.ok(!ids.includes('UNG_941t'));
});

test('genpool: Carrier Whelp 为跨职业 3 费及以下龙池', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const dyn = tracker.dynamicRelated('CATA_556');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((card) => card.id);
  // 「Get a random Dragon that costs (3) or less」不是 Discover：自己就是 1 费龙，
  // 完全可以随机到自己（C-06；旧断言把 Discover 的排除自身规则错套到随机生成上）
  assert.ok(ids.includes('CATA_556'), '随机生成可以产出来源卡自身');
  assert.ok(ids.includes('CATA_DRAGON_2'), '随机龙池不按玩家职业过滤');
  assert.ok(!ids.includes('CATA_DRAGON_4'));
  assert.deepEqual(dyn.costBuckets, { '1': 1, '2': 1 }, '自身（1 费）也占一格');
});

test('genpool: HSJSON Core_ 前缀归一化且不同来源各自排除自身', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const fromCore = tracker.dynamicRelated('Core_UNG_072');
  const fromWon = tracker.dynamicRelated('WON_350');
  assert.ok(fromCore && fromCore.kind === 'genpool');
  assert.ok(fromWon && fromWon.kind === 'genpool');
  assert.ok(!fromCore.cards.some((c) => c.id === 'CORE_UNG_072' || c.id === 'UNG_072'));
  assert.ok(fromWon.cards.some((c) => c.id === 'CORE_UNG_072'));
});

test('genpool: Jeweled Scarab 仅 3 费职业+中立；Wandmaker 仅本职业 1 费法术', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_08', 'FT_STANDARD'), false);
  const scarab = tracker.dynamicRelated('LOE_029');
  assert.ok(scarab && scarab.kind === 'genpool');
  const scarabIds = scarab.cards.map((c) => c.id);
  assert.ok(scarabIds.includes('CS2_023'), '3 费本职业法术');
  assert.ok(!scarabIds.includes('CS2_074'), '他职业 1 费法术不得因费用误入 3 费池');
  assert.ok(!scarabIds.includes('CS2_121'), '2 费嘲讽不得入 3 费池');

  const wand = tracker.dynamicRelated('SCH_160');
  assert.ok(wand && wand.kind === 'genpool');
  const wandIds = wand.cards.map((c) => c.id);
  assert.ok(wandIds.includes('EX1_277'), '本职业 1 费法术');
  assert.ok(!wandIds.includes('NEU_1SP'), 'classOnly 不含中立法术');
  assert.ok(!wandIds.includes('CS2_023'), '3 费法术不得入 1 费池');
});

test('genpool: Journey 含亡语牌；Carrion 仅亡语随从；Illidari/Macaw/Studies 过滤器', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_08', 'FT_STANDARD'), false);

  const journey = tracker.dynamicRelated('OG_072');
  assert.ok(journey && journey.kind === 'genpool');
  const journeyIds = journey.cards.map((c) => c.id);
  assert.ok(journeyIds.includes('DR_MIN'));
  assert.ok(journeyIds.includes('DR_SP'), 'Journey Below 发现亡语牌，含法术');

  const carrion = tracker.dynamicRelated('SCH_300');
  assert.ok(carrion && carrion.kind === 'genpool');
  const carrionIds = carrion.cards.map((c) => c.id);
  assert.ok(carrionIds.includes('DR_MIN'));
  assert.ok(!carrionIds.includes('DR_SP'), 'Carrion Studies 只发现亡语随从');

  const illidariMage = tracker.dynamicRelated('CORE_YOP_001');
  assert.ok(illidariMage && illidariMage.kind === 'genpool');
  assert.ok(!illidariMage.cards.some((c) => c.id === 'OC_A'), 'Discover 默认不含他职业流放牌');

  const dh = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  dh.feedPower(header('HERO_10', 'FT_STANDARD'), false);
  assert.deepEqual(
    dh.dynamicRelated('CORE_YOP_001')?.cards.map((c) => c.id),
    ['OC_A'],
  );

  const macaw = tracker.dynamicRelated('UNG_912');
  assert.ok(macaw && macaw.kind === 'genpool');
  const macawIds = macaw.cards.map((c) => c.id).sort();
  assert.deepEqual(macawIds, ['BEAST_H', 'BEAST_M', 'BEAST_N']);

  assert.deepEqual(
    tracker.dynamicRelated('SCH_237')?.cards.map((c) => c.id),
    ['RUSH_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('SCH_270')?.cards.map((c) => c.id),
    ['SP_A'],
  );
  assert.ok(
    !tracker
      .dynamicRelated('SCH_158')
      ?.cards.map((c) => c.id)
      .includes('DEM_A'),
    'Demonic Studies 不含他职业恶魔',
  );
  assert.ok(
    tracker
      .dynamicRelated('UNG_835')
      ?.cards.map((c) => c.id)
      .includes('CS2_023'),
  );
});

test('genpool: Informant 三职业 Discover 不看玩家职业且不含中立', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const dyn = tracker.dynamicRelated('CFM_321');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((c) => c.id);
  assert.ok(ids.includes('BEAST_H'));
  assert.ok(ids.includes('EX1_390'));
  assert.ok(ids.includes('CFM_940'));
  assert.ok(!ids.includes('CS2_121'), '中立不得进三职业 Discover');
  assert.ok(!ids.includes('NEW1_020'));
  assert.ok(!ids.includes('UNG_941'));
  assert.deepEqual(
    tracker
      .dynamicRelated('WON_331')
      ?.cards.map((c) => c.id)
      .sort(),
    dyn.cards.map((c) => c.id).sort(),
  );
});

test('genpool: Raven Idol 为 Choose One 双池，不混成一张表', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const dyn = tracker.dynamicRelated('LOE_115');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.equal(dyn.branches?.length, 2);
  assert.equal(dyn.branches![0].label, 'minion');
  assert.equal(dyn.branches![1].label, 'spell');
  const minions = dyn.branches![0].cards.map((c) => c.id);
  const spells = dyn.branches![1].cards.map((c) => c.id);
  assert.ok(minions.includes('CS2_121'));
  assert.ok(!minions.includes('CS2_074'));
  assert.ok(spells.includes('CS2_074'));
  assert.ok(spells.includes('SEC_R'));
  assert.ok(!spells.includes('CS2_121'));
  assert.ok(!spells.includes('UNG_941'), '默认 Discover 不含他职业法术');
});

test('genpool: Pack Kodo 为野兽/奥秘/武器并集，不是三张独立查询', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const dyn = tracker.dynamicRelated('BAR_030');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((c) => c.id).sort();
  assert.ok(ids.includes('BEAST_N'));
  assert.ok(ids.includes('SEC_R'));
  assert.ok(ids.includes('WEAP_R'));
  assert.ok(!ids.includes('BEAST_H'), '默认池不含他职业野兽');
  assert.ok(!ids.includes('WEAP_M'));
  assert.ok(!ids.includes('CS2_121'));
});

test('genpool: Warsong Wrangler 只列剩余牌库野兽；无卡组不猜', () => {
  const empty = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  empty.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.equal(empty.dynamicRelated('BAR_037'), null);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [809, 41] })), null);
  const dyn = tracker.dynamicRelated('BAR_037');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.equal(dyn.poolSource, 'deck');
  assert.deepEqual(
    dyn.cards.map((c) => c.id),
    ['BEAST_N'],
  );
});

test('genpool: Reconnaissance 不含玩家职业与中立亡语随从', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_08', 'FT_STANDARD'), false);
  const dyn = tracker.dynamicRelated('AV_710');
  assert.ok(dyn && dyn.kind === 'genpool');
  const ids = dyn.cards.map((c) => c.id);
  assert.ok(ids.includes('WAR_DR'));
  assert.ok(!ids.includes('DR_MIN'), '中立亡语不得进另一职业池');
  assert.ok(!ids.includes('BEAST_M'));
  assert.ok(!ids.includes('DR_SP'), '非法术');
});

test('genpool: Revive Pet 只列本局已亡野兽', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=40 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'CS2_121', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=41 zone=PLAY zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const dyn = tracker.dynamicRelated('AV_333');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.equal(dyn.poolSource, 'died');
  assert.deepEqual(
    dyn.cards.map((c) => c.id),
    ['BEAST_N'],
  );
});

test('genpool: 非 Discover 已亡查询——恶魔 / 亡灵 / ≤3 费', () => {
  assert.deepEqual(genPoolOf('CORE_ICC_831'), {
    source: 'died',
    anyClass: true,
    race: 'DEMON',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('DAL_721'), {
    source: 'died',
    anyClass: true,
    race: 'UNDEAD',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('RLK_812'), {
    source: 'died',
    anyClass: true,
    maxCost: 3,
    type: 'MINION',
  });
  assert.equal(genPoolOf('AV_207')?.mechanic, 'DEATHRATTLE');
  assert.equal(genPoolOf('TOY_607')?.race, 'MECHANICAL');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_07', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'DEM_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=恶魔随从 id=40 zone=PLAY zonePos=1 cardId=DEM_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'UNDEAD_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡灵随从 id=41 zone=PLAY zonePos=1 cardId=UNDEAD_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(42, 'LOOT_383', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=退环境嘲讽 id=42 zone=PLAY zonePos=1 cardId=LOOT_383 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(43, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=43 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('ICC_831')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DAL_721')?.cards.map((c) => c.id),
    ['UNDEAD_A'],
  );
  const animate = tracker.dynamicRelated('RLK_812');
  assert.ok(animate && animate.kind === 'genpool');
  const ids = animate.cards.map((c) => c.id);
  assert.ok(ids.includes('DEM_A'));
  assert.ok(ids.includes('UNDEAD_A'));
  assert.ok(ids.includes('BEAST_N'));
  assert.ok(!ids.includes('LOOT_383'), 'Animate Dead 不含 4 费');
});

test('genpool: 本回合已亡 / 最高费 / 前三只最高费嘲讽', () => {
  assert.deepEqual(genPoolOf('CORE_EX1_190'), {
    source: 'died',
    anyClass: true,
    diedThisTurn: true,
    type: 'MINION',
  });
  assert.equal(genPoolOf('FP1_013')?.diedThisTurn, true);
  assert.equal(genPoolOf('TRL_566')?.race, 'BEAST');
  assert.deepEqual(genPoolOf('CORE_CATA_002'), {
    source: 'died',
    anyClass: true,
    highestCost: true,
    type: 'MINION',
  });
  assert.equal(genPoolOf('TIME_616')?.race, 'UNDEAD');
  assert.equal(genPoolOf('VAC_948')?.highestDistinct, 3);
  assert.equal(genPoolOf('MEND_805')?.diedThisTurn, true);
  assert.equal(genPoolOf('EDR_491')?.mechanic, 'DEATHRATTLE');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=40 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'UNDEAD_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡灵随从 id=41 zone=PLAY zonePos=1 cardId=UNDEAD_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('EX1_190')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'UNDEAD_A'].sort(),
  );

  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')], false);
  tracker.feedPower(
    [
      ...fullEntity(42, 'CS2_121', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=42 zone=PLAY zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(43, 'LOOT_383', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=退环境嘲讽 id=43 zone=PLAY zonePos=1 cardId=LOOT_383 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(44, 'EX1_390', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=牛头人战士 id=44 zone=PLAY zonePos=1 cardId=EX1_390 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(45, 'UNG_072', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Stonehill Defender id=45 zone=PLAY zonePos=1 cardId=UNG_072 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('EX1_190')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_121', 'EX1_390', 'LOOT_383', 'UNG_072'].sort(),
  );
  assert.deepEqual(tracker.dynamicRelated('TRL_566')?.cards, []);
  assert.deepEqual(
    tracker.dynamicRelated('CORE_CATA_002')?.cards.map((c) => c.id),
    ['LOOT_383'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TIME_616')?.cards.map((c) => c.id),
    ['UNDEAD_A'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('VAC_948')
      ?.cards.map((c) => c.id)
      .sort(),
    ['EX1_390', 'LOOT_383', 'UNG_072'].sort(),
  );
});

test('genpool: 最后一只亡语/恶魔、每类型候选、Rest in Peace 双边最高费', () => {
  assert.equal(genPoolOf('DED_008')?.lastDied, true);
  assert.equal(genPoolOf('DED_008')?.mechanic, 'DEATHRATTLE');
  assert.deepEqual(genPoolOf('TOY_886'), {
    source: 'died',
    anyClass: true,
    lastDied: true,
    race: 'DEMON',
    type: 'MINION',
  });
  assert.equal(genPoolOf('DMF_002')?.hasRace, true);
  assert.equal(genPoolOf('VAC_457')?.branches?.length, 2);
  assert.equal(genPoolOf('VAC_457')?.branches?.[1]?.filter.source, 'oppDied');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'DR_MIN', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡语随从 id=40 zone=PLAY zonePos=1 cardId=DR_MIN player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'DEM_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=恶魔随从 id=41 zone=PLAY zonePos=1 cardId=DEM_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(42, 'WAR_DR', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=战士亡语 id=42 zone=PLAY zonePos=1 cardId=WAR_DR player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(43, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=43 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(44, 'CS2_121', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=44 zone=PLAY zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(45, 'LOOT_383', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=退环境嘲讽 id=45 zone=PLAY zonePos=1 cardId=LOOT_383 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(80, 'UNDEAD_A', 'PLAY', 2, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡灵随从 id=80 zone=PLAY zonePos=1 cardId=UNDEAD_A player=2] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(81, 'BEAST_N', 'PLAY', 2, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=81 zone=PLAY zonePos=1 cardId=BEAST_N player=2] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('DED_008')?.cards.map((c) => c.id),
    ['WAR_DR'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TOY_886')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  const typed = tracker.dynamicRelated('DMF_002')?.cards.map((c) => c.id) ?? [];
  assert.ok(typed.includes('DEM_A'));
  assert.ok(typed.includes('BEAST_N'));
  assert.ok(!typed.includes('DR_MIN'), '无种族亡语不是类型候选');
  assert.ok(!typed.includes('CS2_121'), '无种族嘲讽不是类型候选');
  const rest = tracker.dynamicRelated('VAC_457');
  assert.ok(rest && rest.kind === 'genpool' && rest.branches);
  assert.equal(rest.branches.length, 2);
  assert.deepEqual(
    rest.branches[0]?.cards.map((c) => c.id),
    ['LOOT_383'],
  );
  assert.deepEqual(
    rest.branches[1]?.cards.map((c) => c.id),
    ['UNDEAD_A'],
  );
});

test('genpool: Basaleph 只列上一回合之后阵亡的亡灵', () => {
  assert.equal(genPoolOf('RLK_832')?.diedAfterMyLastTurn, true);
  assert.equal(genPoolOf('RLK_832')?.race, 'UNDEAD');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'UNDEAD_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡灵随从 id=40 zone=PLAY zonePos=1 cardId=UNDEAD_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('RLK_832')?.cards.map((c) => c.id),
    ['UNDEAD_A'],
  );

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('RLK_832')?.cards,
    [],
    '第一回合阵亡的亡灵不算上一回合之后',
  );

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=4'),
      ...fullEntity(41, 'UNDEAD_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡灵随从 id=41 zone=PLAY zonePos=1 cardId=UNDEAD_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('RLK_832')?.cards.map((c) => c.id),
    ['UNDEAD_A'],
  );
});

test('genpool: Southsea Scoundrel 未导入对手卡组为空；导入后只列 remaining', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const empty = tracker.dynamicRelated('BAR_081');
  assert.ok(empty && empty.kind === 'genpool');
  assert.equal(empty.poolSource, 'oppDeck');
  assert.deepEqual(empty.cards, []);

  assert.equal(tracker.importOpponentDeck(makeCode({ heroes: [7], x1: [809, 41] })), null);
  const dyn = tracker.dynamicRelated('BAR_081');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.deepEqual(dyn.cards.map((c) => c.id).sort(), ['BEAST_N', 'CS2_121'].sort());
});

test('genpool: Burgle 用对手职业且职业未知不猜；手牌恶魔只看手里', () => {
  const unknown = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  // 对手职业未知：隐藏（null），不显示一个空池（C-09）
  assert.equal(unknown.dynamicRelated('AT_033'), null);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  const burgle = tracker.dynamicRelated('AT_033');
  assert.ok(burgle && burgle.kind === 'genpool');
  assert.equal(burgle.poolSource, 'oppClass');
  const ids = burgle.cards.map((c) => c.id);
  assert.ok(ids.includes('BEAST_M'));
  assert.ok(ids.includes('WEAP_M'));
  assert.ok(ids.includes('DR_SP'));
  assert.ok(!ids.includes('CS2_121'), '对手职业 Discover 不含中立');
  assert.ok(!ids.includes('CS2_074'));
  assert.ok(!ids.includes('UNG_941'), '标准不含退环境法师牌');

  assert.deepEqual(genPoolOf('BRM_030'), { source: 'oppClass', classOnly: true, type: 'SPELL' });
  const nef = tracker.dynamicRelated('BRM_030');
  assert.ok(nef && nef.kind === 'genpool');
  const nefIds = nef.cards.map((c) => c.id);
  assert.ok(nefIds.includes('CS2_023'));
  assert.ok(nefIds.includes('DR_SP'));
  assert.ok(!nefIds.includes('BEAST_M'), 'Nefarian 只加法术');
  assert.ok(!nefIds.includes('UNG_941'));

  tracker.feedPower(
    [
      ...fullEntity(60, 'DEM_A', 'HAND', 1, 'MINION'),
      ...fullEntity(61, 'CS2_121', 'HAND', 1, 'MINION'),
    ],
    false,
  );
  const hand = tracker.dynamicRelated('AV_264');
  assert.ok(hand && hand.kind === 'genpool');
  assert.equal(hand.poolSource, 'hand');
  assert.deepEqual(
    hand.cards.map((c) => c.id),
    ['DEM_A'],
  );
});

test('genpool: Beaststalker Tavish 只列 AV_113t* Improved Secrets，不含别套 token', () => {
  const tavishIds = ['AV_113t1', 'AV_113t2', 'AV_113t3', 'AV_113t7', 'AV_113t8', 'AV_113t9'];
  assert.deepEqual(genPoolOf('AV_113')?.ids, tavishIds);
  assert.equal(genPoolOf('AV_113')?.anyClass, true);
  assert.ok(!tavishIds.includes('MAW_010t'));

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const dyn = tracker.dynamicRelated('AV_113');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.deepEqual(dyn.cards.map((c) => c.id).sort(), [...tavishIds].sort());
  assert.ok(!dyn.cards.some((c) => c.id === 'MAW_010t'));
  assert.ok(!dyn.cards.some((c) => c.id === 'SEC_R'));
});

test('genpool: Habeas Corpses 列全部已亡随从；Counterfeit Blade 只列亡语', () => {
  assert.deepEqual(genPoolOf('CORE_MAW_002'), {
    source: 'died',
    anyClass: true,
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('SW_310'), {
    source: 'died',
    anyClass: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
  });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'DR_MIN', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡语随从 id=40 zone=PLAY zonePos=1 cardId=DR_MIN player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=41 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const habeas = tracker.dynamicRelated('MAW_002');
  assert.ok(habeas && habeas.kind === 'genpool');
  assert.deepEqual(habeas.cards.map((c) => c.id).sort(), ['BEAST_N', 'DR_MIN'].sort());
  assert.deepEqual(
    tracker.dynamicRelated('SW_310')?.cards.map((c) => c.id),
    ['DR_MIN'],
  );
});

test('genpool: 灌注/升级 token 沿用已亡恶魔或复活池', () => {
  assert.deepEqual(genPoolOf('MAW_012t'), genPoolOf('MAW_012'));
  assert.deepEqual(genPoolOf('BT_309t'), {
    source: 'died',
    anyClass: true,
    race: 'DEMON',
    type: 'MINION',
  });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'DEM_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=恶魔随从 id=40 zone=PLAY zonePos=1 cardId=DEM_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=41 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('MAW_012t')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('BT_309t')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
});

test('genpool: 本局已打出——1 费 / 邪能法术 / 亡语 / 1 攻或 1 血随从', () => {
  assert.deepEqual(genPoolOf('CATA_560'), { source: 'played', anyClass: true, cost: 1 });
  assert.equal(genPoolOf('TRL_065')?.type, 'SPELL');
  assert.equal(genPoolOf('ETC_532')?.type, 'SPELL');
  assert.equal(genPoolOf('SW_044')?.spellSchool, 'FEL');
  assert.equal(genPoolOf('MIS_102')?.mechanic, 'DEATHRATTLE');
  assert.equal(genPoolOf('TIME_103')?.excludeSelf, false);
  assert.deepEqual(genPoolOf('TOY_960')?.any, [{ attack: 1 }, { health: 1 }]);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const empty = tracker.dynamicRelated('CATA_560');
  assert.ok(empty && empty.kind === 'genpool');
  assert.equal(empty.poolSource, 'played');
  assert.deepEqual(empty.cards, []);

  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(70, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...playFromHand(70, 'CS2_074', '致命药膏'),
      ...fullEntity(71, 'FEL_SP', 'HAND', 1, 'SPELL'),
      ...playFromHand(71, 'FEL_SP', '邪能法术'),
      ...fullEntity(72, 'DR_MIN', 'HAND', 1, 'MINION'),
      ...playFromHand(72, 'DR_MIN', '亡语随从'),
      ...fullEntity(73, 'BEAST_N', 'HAND', 1, 'MINION'),
      ...playFromHand(73, 'BEAST_N', '中立野兽'),
      ...fullEntity(74, 'DEM_A', 'HAND', 1, 'MINION'),
      ...playFromHand(74, 'DEM_A', '恶魔随从'),
      ...fullEntity(75, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(75, 'CS2_121', '霜狼步兵'),
    ],
    false,
  );

  assert.deepEqual(
    tracker
      .dynamicRelated('CATA_560')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'CS2_074'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('SW_044')?.cards.map((c) => c.id),
    ['FEL_SP'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('MIS_102')?.cards.map((c) => c.id),
    ['DR_MIN'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('TOY_960')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'DEM_A'].sort(),
  );
  const zuljin = tracker.dynamicRelated('TRL_065');
  assert.ok(zuljin && zuljin.kind === 'genpool');
  const spellIds = zuljin.cards.map((c) => c.id).sort();
  assert.deepEqual(spellIds, ['CS2_074', 'FEL_SP'].sort());
  assert.ok(!spellIds.includes('DR_MIN'));
  const chromie = tracker.dynamicRelated('TIME_103');
  assert.ok(chromie && chromie.kind === 'genpool');
  const allIds = chromie.cards.map((c) => c.id);
  assert.ok(allIds.includes('CS2_074'));
  assert.ok(allIds.includes('CS2_121'));
  assert.ok(allIds.includes('DR_MIN'));
});

test('genpool: lastPlayed 只留时间线上最后一张匹配牌，并跳过查询卡自身', () => {
  assert.equal(genPoolOf('VAC_961')?.lastPlayed, true);
  assert.equal(genPoolOf('VAC_961')?.cost, 1);
  assert.equal(genPoolOf('DED_515')?.minCost, 6);
  assert.equal(genPoolOf('GDB_461')?.race, 'DRAENEI');
  assert.equal(genPoolOf('BOT_434')?.type, 'MINION');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('VAC_961')?.cards, []);

  tracker.feedPower(
    [
      ...fullEntity(80, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...playFromHand(80, 'CS2_074', '致命药膏'),
      ...fullEntity(81, 'BEAST_N', 'HAND', 1, 'MINION'),
      ...playFromHand(81, 'BEAST_N', '中立野兽'),
      ...fullEntity(82, 'BIG_SP', 'HAND', 1, 'SPELL'),
      ...playFromHand(82, 'BIG_SP', '高费法术'),
      ...fullEntity(83, 'FEL_SP', 'HAND', 1, 'SPELL'),
      ...playFromHand(83, 'FEL_SP', '邪能法术'),
      ...fullEntity(84, 'DRAENEI_A', 'HAND', 1, 'MINION'),
      ...playFromHand(84, 'DRAENEI_A', '德莱尼随从'),
      ...fullEntity(85, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(85, 'CS2_121', '霜狼步兵'),
    ],
    false,
  );

  assert.deepEqual(
    tracker.dynamicRelated('VAC_961')?.cards.map((c) => c.id),
    ['BEAST_N'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DED_515')?.cards.map((c) => c.id),
    ['BIG_SP'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GDB_461')?.cards.map((c) => c.id),
    ['DRAENEI_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('BOT_434')?.cards.map((c) => c.id),
    ['CS2_121'],
  );
});

test('genpool: 对手上一张已打出——任意 / 法术 / 随从', () => {
  assert.equal(genPoolOf('CORE_CS3_005')?.source, 'oppPlayed');
  assert.equal(genPoolOf('TTN_859')?.lastPlayed, true);
  assert.equal(genPoolOf('RLK_608')?.type, 'SPELL');
  assert.equal(genPoolOf('DINO_407')?.type, 'MINION');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('CS3_005')?.cards, []);

  tracker.feedPower(
    [
      ...playOppFromHand(90, 'CS2_023', '奥术智慧'),
      ...playOppFromHand(91, 'BEAST_M', '法师野兽', 'MINION'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('CS3_005')?.cards.map((c) => c.id),
    ['BEAST_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TTN_859')?.cards.map((c) => c.id),
    ['BEAST_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('RLK_608')?.cards.map((c) => c.id),
    ['CS2_023'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DINO_407')?.cards.map((c) => c.id),
    ['BEAST_M'],
  );
});

test('genpool: Tyr 按职业复活 2/3/4 攻，不含中立与他职业', () => {
  assert.equal(genPoolOf('TTN_857')?.branches?.length, 3);
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_05', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'PAL_ATK2', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=圣骑士2攻 id=40 zone=PLAY zonePos=1 cardId=PAL_ATK2 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'PAL_ATK3', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=圣骑士3攻 id=41 zone=PLAY zonePos=1 cardId=PAL_ATK3 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(42, 'PAL_ATK4', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=圣骑士4攻 id=42 zone=PLAY zonePos=1 cardId=PAL_ATK4 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(43, 'ROG_ATK2', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=潜行者2攻 id=43 zone=PLAY zonePos=1 cardId=ROG_ATK2 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(44, 'CS2_121', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=44 zone=PLAY zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const dyn = tracker.dynamicRelated('TTN_857');
  assert.ok(dyn && dyn.kind === 'genpool');
  assert.deepEqual(
    dyn.branches?.map((b) => b.label),
    ['atk2', 'atk3', 'atk4'],
  );
  assert.deepEqual(
    dyn.branches?.[0].cards.map((c) => c.id),
    ['PAL_ATK2'],
  );
  assert.deepEqual(
    dyn.branches?.[1].cards.map((c) => c.id),
    ['PAL_ATK3'],
  );
  assert.deepEqual(
    dyn.branches?.[2].cards.map((c) => c.id),
    ['PAL_ATK4'],
  );
});

test("genpool: Tyr's Tears 仅本职业已亡随从", () => {
  assert.deepEqual(genPoolOf('TTN_855t'), { source: 'died', classOnly: true, type: 'MINION' });
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_05', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'PAL_ATK2', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=圣骑士2攻 id=40 zone=PLAY zonePos=1 cardId=PAL_ATK2 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(44, 'CS2_121', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=44 zone=PLAY zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('TTN_855t')?.cards.map((c) => c.id),
    ['PAL_ATK2'],
  );
});

test('genpool: 本局弃牌——Soulwarden 任意 / Dinomancer 仅随从，不含阵亡与被磨', () => {
  assert.deepEqual(genPoolOf('TRL_247'), { source: 'discarded', anyClass: true });
  assert.deepEqual(genPoolOf('UNG_830'), { source: 'discarded', anyClass: true, type: 'MINION' });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('TRL_247')?.cards, []);

  tracker.feedPower(
    [
      ...fullEntity(50, 'CS2_023', 'HAND', 1, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=奥术智慧 id=50 zone=HAND zonePos=1 cardId=CS2_023 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(51, 'CS2_121', 'HAND', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=51 zone=HAND zonePos=1 cardId=CS2_121 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(52, 'BEAST_N', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=中立野兽 id=52 zone=PLAY zonePos=1 cardId=BEAST_N player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(53, 'DEM_A', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=恶魔随从 id=53 zone=DECK zonePos=0 cardId=DEM_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const soul = tracker.dynamicRelated('TRL_247');
  assert.ok(soul && soul.kind === 'genpool');
  assert.equal(soul.poolSource, 'discarded');
  assert.deepEqual(soul.cards.map((c) => c.id).sort(), ['CS2_023', 'CS2_121'].sort());
  assert.deepEqual(
    tracker.dynamicRelated('UNG_830')?.cards.map((c) => c.id),
    ['CS2_121'],
  );
});

test('genpool: Shudderwock / Velen / 已打出法术（Orb / Dawngrasp）', () => {
  assert.deepEqual(genPoolOf('GIL_820'), {
    source: 'played',
    anyClass: true,
    mechanic: 'BATTLECRY',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('GDB_131'), { source: 'played', anyClass: true, race: 'DRAENEI' });
  assert.equal(genPoolOf('TOY_378')?.type, 'SPELL');
  assert.equal(genPoolOf('AV_200')?.type, 'SPELL');

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(60, 'UNG_072', 'HAND', 1, 'MINION'),
      ...playFromHand(60, 'UNG_072', 'Stonehill Defender'),
      ...fullEntity(61, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(61, 'CS2_121', '霜狼步兵'),
      ...fullEntity(62, 'DRAENEI_A', 'HAND', 1, 'MINION'),
      ...playFromHand(62, 'DRAENEI_A', '德莱尼随从'),
      ...fullEntity(63, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...playFromHand(63, 'CS2_074', '致命药膏'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('GIL_820')?.cards.map((c) => c.id),
    ['UNG_072'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GDB_131')?.cards.map((c) => c.id),
    ['DRAENEI_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TOY_378')?.cards.map((c) => c.id),
    ['CS2_074'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('AV_200')?.cards.map((c) => c.id),
    ['CS2_074'],
  );
});

test('genpool: playedThisTurn 只留当前回合时间线，Vargoth 法术 / 圣窟神圣 / Slice and Dice 全部', () => {
  assert.deepEqual(genPoolOf('DAL_558'), {
    source: 'played',
    anyClass: true,
    playedThisTurn: true,
    type: 'SPELL',
  });
  assert.deepEqual(genPoolOf('TLC_430'), {
    source: 'played',
    anyClass: true,
    playedThisTurn: true,
    type: 'SPELL',
    spellSchool: 'HOLY',
  });
  assert.deepEqual(genPoolOf('JAIL_500'), {
    source: 'played',
    anyClass: true,
    playedThisTurn: true,
  });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('DAL_558')?.cards, []);

  tracker.feedPower(
    [
      ...fullEntity(90, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...playFromHand(90, 'CS2_074', '致命药膏'),
      ...fullEntity(91, 'HOLY_SP', 'HAND', 1, 'SPELL'),
      ...playFromHand(91, 'HOLY_SP', '神圣法术'),
      ...fullEntity(92, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(92, 'CS2_121', '霜狼步兵'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('DAL_558')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_074', 'HOLY_SP'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('TLC_430')?.cards.map((c) => c.id),
    ['HOLY_SP'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('JAIL_500')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_074', 'CS2_121', 'HOLY_SP'].sort(),
  );

  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')], false);
  assert.deepEqual(tracker.dynamicRelated('DAL_558')?.cards, []);
  assert.deepEqual(tracker.dynamicRelated('TLC_430')?.cards, []);
  assert.deepEqual(tracker.dynamicRelated('JAIL_500')?.cards, []);

  tracker.feedPower(
    [...fullEntity(93, 'FEL_SP', 'HAND', 1, 'SPELL'), ...playFromHand(93, 'FEL_SP', '邪能法术')],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('DAL_558')?.cards.map((c) => c.id),
    ['FEL_SP'],
  );
  assert.deepEqual(tracker.dynamicRelated('TLC_430')?.cards, []);
  assert.deepEqual(
    tracker.dynamicRelated('JAIL_500')?.cards.map((c) => c.id),
    ['FEL_SP'],
  );
});

test('genpool: firstPlayed 本回合第一只战吼随从（Bolner）', () => {
  assert.deepEqual(genPoolOf('SW_115'), {
    source: 'played',
    anyClass: true,
    firstPlayed: true,
    playedThisTurn: true,
    mechanic: 'BATTLECRY',
    type: 'MINION',
  });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(94, 'UNG_072', 'HAND', 1, 'MINION'),
      ...playFromHand(94, 'UNG_072', 'Stonehill Defender'),
      ...fullEntity(95, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(95, 'CS2_121', '霜狼步兵'),
      ...fullEntity(96, 'BC_MIN2', 'HAND', 1, 'MINION'),
      ...playFromHand(96, 'BC_MIN2', '第二战吼'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('SW_115')?.cards.map((c) => c.id),
    ['UNG_072'],
  );

  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')], false);
  assert.deepEqual(tracker.dynamicRelated('SW_115')?.cards, []);
  tracker.feedPower(
    [...fullEntity(97, 'BC_MIN2', 'HAND', 1, 'MINION'), ...playFromHand(97, 'BC_MIN2', '第二战吼')],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('SW_115')?.cards.map((c) => c.id),
    ['BC_MIN2'],
  );
});

test('genpool: playedLastTurn 取该侧上一完整回合，不含本回合', () => {
  assert.deepEqual(genPoolOf('VAC_415'), {
    source: 'played',
    anyClass: true,
    playedLastTurn: true,
    excludeSelf: false,
  });
  assert.deepEqual(genPoolOf('WW_053'), {
    source: 'oppPlayed',
    anyClass: true,
    playedLastTurn: true,
    excludeSelf: false,
  });

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('VAC_415')?.cards, []);
  assert.deepEqual(tracker.dynamicRelated('WW_053')?.cards, []);

  tracker.feedPower(
    [
      ...fullEntity(100, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...playFromHand(100, 'CS2_074', '致命药膏'),
      ...fullEntity(101, 'CS2_121', 'HAND', 1, 'MINION'),
      ...playFromHand(101, 'CS2_121', '霜狼步兵'),
    ],
    false,
  );
  assert.deepEqual(tracker.dynamicRelated('VAC_415')?.cards, [], '首回合尚无上一回合');

  tracker.feedPower(
    [
      ...toOppTurn(2),
      ...playOppFromHand(102, 'CS2_023', '奥术智慧'),
      ...playOppFromHand(103, 'BEAST_M', '法师野兽', 'MINION'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('VAC_415')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_074', 'CS2_121'].sort(),
  );
  assert.deepEqual(tracker.dynamicRelated('WW_053')?.cards, [], '对手正在进行的回合还不是上一回合');

  tracker.feedPower(
    [
      ...toMyTurn(3),
      ...fullEntity(104, 'FEL_SP', 'HAND', 1, 'SPELL'),
      ...playFromHand(104, 'FEL_SP', '邪能法术'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('VAC_415')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_074', 'CS2_121'].sort(),
    '本回合新打牌不得进上一回合池',
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('WW_053')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_M', 'CS2_023'].sort(),
  );
});

test('genpool: Nightshade Bud 牌库随从/法术双分支；Service Bell 仅本职业', () => {
  assert.equal(genPoolOf('REV_311')?.branches?.length, 2);
  assert.deepEqual(genPoolOf('REV_948'), { source: 'deck', classOnly: true });
  assert.deepEqual(
    genPoolOf('CORE_REV_311')?.branches?.map((b) => b.label),
    ['minion', 'spell'],
  );

  const empty = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  empty.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.equal(empty.dynamicRelated('REV_311'), null);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [809, 50, 810, 41] })), null);
  const bud = tracker.dynamicRelated('REV_311');
  assert.ok(bud && bud.kind === 'genpool');
  assert.deepEqual(
    bud.branches?.map((b) => b.label),
    ['minion', 'spell'],
  );
  assert.deepEqual(bud.branches?.[0].cards.map((c) => c.id).sort(), ['BEAST_N', 'CS2_121'].sort());
  assert.deepEqual(bud.branches?.[1].cards.map((c) => c.id).sort(), ['CS2_074', 'SEC_R'].sort());
  const bell = tracker.dynamicRelated('REV_948');
  assert.ok(bell && bell.kind === 'genpool');
  assert.equal(bell.poolSource, 'deck');
  assert.deepEqual(bell.cards.map((c) => c.id).sort(), ['CS2_074', 'SEC_R'].sort());
});

test('genpool: 对手牌库复制/发现 + 己方牌库漏网 Discover', () => {
  assert.equal(genPoolOf('EX1_339')?.source, 'oppDeck');
  assert.equal(genPoolOf('VAN_EX1_345')?.type, 'MINION');
  assert.equal(genPoolOf('LOOT_353')?.type, 'SPELL');
  assert.equal(genPoolOf('GDB_451')?.type, 'SPELL');
  assert.equal(genPoolOf('NX2_026')?.race, 'DEMON');
  assert.equal(genPoolOf('TIME_432')?.branches?.length, 2);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  assert.deepEqual(tracker.dynamicRelated('EX1_339')?.cards, []);
  assert.equal(tracker.importOpponentDeck(makeCode({ heroes: [7], x1: [809, 50, 804] })), null);
  assert.deepEqual(
    tracker
      .dynamicRelated('EX1_339')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'CS2_074', 'DEM_A'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('EX1_345')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'DEM_A'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('LOOT_353')?.cards.map((c) => c.id),
    ['CS2_074'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('CFM_605')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEAST_N', 'CS2_074', 'DEM_A'].sort(),
  );

  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [809, 50, 804] })), null);
  assert.deepEqual(
    tracker.dynamicRelated('NX2_026')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GDB_451')?.cards.map((c) => c.id),
    ['CS2_074'],
  );
  const fate = tracker.dynamicRelated('TIME_432');
  assert.ok(fate && fate.kind === 'genpool');
  assert.deepEqual(
    fate.branches?.map((b) => b.label),
    ['mine', 'opp'],
  );
  assert.deepEqual(
    fate.branches?.[0].cards.map((c) => c.id).sort(),
    ['BEAST_N', 'CS2_074', 'DEM_A'].sort(),
  );
  assert.deepEqual(
    fate.branches?.[1].cards.map((c) => c.id).sort(),
    ['BEAST_N', 'CS2_074', 'DEM_A'].sort(),
  );
});

test('genpool: 手牌召唤/施放——亡语上限 / 恶魔 / ≥5 攻 / 最高费法术', () => {
  assert.deepEqual(genPoolOf('BAR_325'), {
    source: 'hand',
    anyClass: true,
    mechanic: 'DEATHRATTLE',
    type: 'MINION',
    maxCost: 3,
  });
  assert.equal(genPoolOf('UNG_086')?.minAttack, 5);
  assert.equal(genPoolOf('SW_109')?.highestCost, true);
  assert.equal(genPoolOf('WON_324')?.race, 'DEMON');
  assert.equal(genPoolOf('SCH_181')?.any?.length, 2);
  assert.deepEqual(genPoolOf('FP1_022'), {
    source: 'hand',
    anyClass: true,
    race: 'DEMON',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('CORE_FP1_022'), {
    source: 'hand',
    anyClass: true,
    race: 'DEMON',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('OG_317'), {
    source: 'hand',
    anyClass: true,
    race: 'DRAGON',
    type: 'MINION',
  });
  assert.deepEqual(genPoolOf('ETC_329'), { source: 'hand', anyClass: true, type: 'MINION' });
  assert.deepEqual(genPoolOf('REV_370'), { source: 'hand', anyClass: true, type: 'MINION' });
  assert.deepEqual(genPoolOf('TIME_850')?.ids, ['TIME_850', 'TIME_850t', 'TIME_850t1']);
  assert.deepEqual(genPoolOf('TIME_850t')?.source, 'hand');
  assert.deepEqual(genPoolOf('TIME_850t1')?.ids, ['TIME_850', 'TIME_850t', 'TIME_850t1']);

  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_04', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(200, 'DR_MIN', 'HAND', 1, 'MINION'),
      ...fullEntity(201, 'CS2_121', 'HAND', 1, 'MINION'),
      ...fullEntity(202, 'DEM_A', 'HAND', 1, 'MINION'),
      ...fullEntity(203, 'ATK5_H', 'HAND', 1, 'MINION'),
      ...fullEntity(204, 'CS2_074', 'HAND', 1, 'SPELL'),
      ...fullEntity(205, 'CS2_023', 'HAND', 1, 'SPELL'),
      ...fullEntity(206, 'FEL_SP', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('BAR_325')?.cards.map((c) => c.id),
    ['DR_MIN'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('BOT_069')
      ?.cards.map((c) => c.id)
      .sort(),
    ['ATK5_H', 'CS2_121', 'DEM_A', 'DR_MIN'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('CFM_750')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('UNG_086')?.cards.map((c) => c.id),
    ['ATK5_H'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('SW_109')?.cards.map((c) => c.id),
    ['CS2_023'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('AV_286')?.cards.map((c) => c.id),
    ['FEL_SP'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('SCH_181')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('FP1_022')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('ETC_329')
      ?.cards.map((c) => c.id)
      .sort(),
    ['ATK5_H', 'CS2_121', 'DEM_A', 'DR_MIN'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('REV_370')
      ?.cards.map((c) => c.id)
      .sort(),
    ['ATK5_H', 'CS2_121', 'DEM_A', 'DR_MIN'].sort(),
  );
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [809, 804] })), null);
  assert.deepEqual(
    tracker.dynamicRelated('SCH_181')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
});

test("genpool: Lo'Gosh Blood Fighter 只列手牌里的 Blood Fighter", () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_01', 'FT_WILD'), false);
  tracker.feedPower(
    [
      ...fullEntity(200, 'TIME_850t', 'HAND', 1, 'MINION'),
      ...fullEntity(201, 'TIME_850t1', 'HAND', 1, 'MINION'),
      ...fullEntity(202, 'CS2_121', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('TIME_850')
      ?.cards.map((c) => c.id)
      .sort(),
    ['TIME_850t', 'TIME_850t1'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('TIME_850t')?.cards.map((c) => c.id),
    ['TIME_850t1'],
  );
});

test('poolRules 表级不变量：GENPOOL / DRAW_POOL 内 id 不走名称兜底；英雄皮肤不查墓地（C-01）', () => {
  // 真实卡名：此前夹具无真名，恩佐斯正则从未被触发
  const real = [
    card({
      id: 'DMF_002',
      dbfId: 61091,
      name: "N'Zoth, God of the Deep",
      cost: 10,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'DARKMOON_FAIRE',
    }),
    card({
      id: 'WON_057',
      dbfId: 105473,
      name: '玛瑙主教',
      cost: 5,
      type: 'MINION',
      cardClass: 'PRIEST',
      collectible: true,
      set: 'WONDERS',
    }),
    card({
      id: 'HERO_07at',
      dbfId: 93312,
      name: "N'Zoth, Last Resort",
      cost: 0,
      type: 'HERO',
      cardClass: 'WARLOCK',
      collectible: true,
      set: 'HERO_SKINS',
    }),
    card({
      id: 'OG_133',
      dbfId: 38496,
      name: "N'Zoth, the Corruptor",
      cost: 10,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      set: 'OG',
    }),
  ];
  for (const c of real) {
    const declared = GENPOOL_RULES[c.id] !== undefined || drawPoolOf(c.id) !== undefined;
    assert.equal(hasDeclaredPoolRule(c.id), declared, c.id);
  }
  assert.equal(poolKindOf('DMF_002', "N'Zoth, God of the Deep", 'MINION'), undefined);
  assert.equal(poolKindOf('DMF_002', '恩佐斯，深海之神', 'MINION'), undefined);
  assert.equal(poolKindOf('WON_057', '玛瑙主教', 'MINION'), undefined);
  assert.equal(poolKindOf('HERO_07at', "N'Zoth, Last Resort", 'HERO'), undefined, '英雄皮肤');
  assert.equal(poolKindOf('HERO_07at', '恩佐斯，最后的手段', 'HERO'), undefined);
  assert.equal(
    poolKindOf('OG_133', "N'Zoth, the Corruptor", 'MINION'),
    'deathrattle',
    '白名单仍生效',
  );
  assert.equal(
    poolKindOf('OG_999', '恩佐斯，深渊之神', 'MINION'),
    'deathrattle',
    '未知新卡仍走兜底',
  );
  assert.equal(poolKindOf('OG_999', '恩佐斯，深渊之神'), 'deathrattle', '类型未知也允许兜底');
  // 表级不变量：全表扫描——任何有声明式规则的 id，换上什么名字都不得被兜底命中
  const NAMES = [
    "N'Zoth, God of the Deep",
    '恩佐斯，深海之神',
    'Anyfin Can Happen',
    '玛瑙主教',
    '复活术',
  ];
  for (const id of [...Object.keys(GENPOOL_RULES), ...Object.keys(DRAW_POOL_RULES)]) {
    if (POOL_RULES[id]) continue;
    for (const name of NAMES) {
      assert.equal(poolKindOf(id, name, 'MINION'), undefined, `${id} 被名称兜底命中：${name}`);
    }
  }

  // 端到端：真名 DMF_002 悬停必须弹「各种族一只」生成池（genpool），不是亡语池（affected）
  const tracker = new Tracker(cardsDb([...makeCards(), ...real]), () => defaultSettings('zh-CN'));
  tracker.feedPower(header('HERO_07at', 'FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'DEM_A', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=恶魔随从 id=40 zone=PLAY zonePos=1 cardId=DEM_A player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'DR_MIN', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=亡语随从 id=41 zone=PLAY zonePos=1 cardId=DR_MIN player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const nzoth = tracker.dynamicRelated('DMF_002');
  assert.ok(nzoth && nzoth.kind === 'genpool', '走生成池而不是墓地亡语池');
  assert.deepEqual(
    nzoth.cards.map((c) => c.id),
    ['DEM_A'],
    '各种族一只：无种族亡语不是候选',
  );
  const bishop = tracker.dynamicRelated('WON_057');
  assert.ok(bishop && bishop.kind === 'genpool', '玛瑙主教复刻走 GENPOOL 规则（格式裁剪）');
  assert.equal(tracker.dynamicRelated('HERO_07at'), null, '英雄皮肤不弹亡语池');
});
