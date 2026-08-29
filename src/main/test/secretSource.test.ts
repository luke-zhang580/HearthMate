import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { secretIdsFromRelatedCards, secretSourceEliminations } from '../hs/secrets';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);

function fullEntity(
  id: number,
  cardId: string,
  zone: string,
  controller: number,
  cardType: string,
  extraTags: string[] = [],
): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
    ...extraTags.map((t) => P(`    ${t}`)),
  ];
}

test('secretIdsFromRelatedCards：必须全是奥秘才收窄', () => {
  assert.equal(secretIdsFromRelatedCards([]), undefined);
  assert.equal(
    secretIdsFromRelatedCards([
      { id: 'EX1_287', type: 'SPELL', mechanics: ['SECRET'] },
      { id: 'CS2_029', type: 'SPELL' },
    ]),
    undefined,
  );
  assert.deepEqual(
    secretIdsFromRelatedCards([
      { id: 'CORE_EX1_287', type: 'SPELL', mechanics: ['SECRET'] },
      { id: 'EX1_289', type: 'SPELL', mechanics: ['SECRET'] },
    ]),
    ['EX1_287', 'EX1_289'],
  );
});

test('secretSourceEliminations：允许集与职业池无交集则放弃', () => {
  const pool = ['EX1_287', 'EX1_289', 'EX1_294'];
  assert.deepEqual(secretSourceEliminations(pool, ['EX1_287']), ['EX1_289', 'EX1_294']);
  assert.deepEqual(secretSourceEliminations(pool, ['EX1_610']), []);
  assert.deepEqual(secretSourceEliminations(pool, undefined), []);
});

test('tracker：创建者 RELATED 全是奥秘时收窄候选', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'EX1_287',
      dbfId: 113,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
    },
    {
      id: 'EX1_289',
      dbfId: 192,
      name: '寒冰护体',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
    },
    {
      id: 'EX1_294',
      dbfId: 195,
      name: '镜像实体',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
    },
    {
      id: 'FYR_FIRE',
      dbfId: 9001,
      name: '火源造密',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'EX1_294'],
    },
    {
      id: 'MIXED_GEN',
      dbfId: 9002,
      name: '混池',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'CS2_029'],
    },
    {
      id: 'CS2_029',
      dbfId: 315,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=ZONE value=PLAY'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=10'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=11'),
      ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
      ...fullEntity(50, 'FYR_FIRE', 'PLAY', 2, 'MINION'),
      G('GameType=GT_RANKED'),
      G('FormatType=FT_STANDARD'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('FULL_ENTITY - Creating ID=70 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('    tag=CREATOR value=50'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  const byId = new Map(vm!.candidates.map((c) => [c.cardId, c.possible]));
  assert.equal(byId.get('EX1_287'), true);
  assert.equal(byId.get('EX1_294'), true);
  assert.equal(byId.get('EX1_289'), false);
});

test('tracker：RELATED 混有非奥秘则不收窄', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'EX1_287',
      dbfId: 113,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
    },
    {
      id: 'EX1_289',
      dbfId: 192,
      name: '寒冰护体',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
    },
    {
      id: 'MIXED_GEN',
      dbfId: 9002,
      name: '混池',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'CS2_029'],
    },
    {
      id: 'CS2_029',
      dbfId: 315,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=ZONE value=PLAY'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=10'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=11'),
      ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
      ...fullEntity(50, 'MIXED_GEN', 'PLAY', 2, 'MINION'),
      G('GameType=GT_RANKED'),
      G('FormatType=FT_STANDARD'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('FULL_ENTITY - Creating ID=70 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('    tag=CREATOR value=50'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  assert.equal(vm!.candidates.filter((c) => c.possible).length, vm!.candidates.length);
});
