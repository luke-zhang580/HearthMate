import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, CardData } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);

function fullEntity(
  id: number,
  cardId: string,
  zone: string,
  controller: number,
  cardType: string,
): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

/** 假卡：CORE 标准奥秘 + DALARAN 狂野奥秘 */
function fakeCards(): CardData[] {
  return [
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什·地狱咆哮',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜·普罗德摩尔',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'CORE_SECRET',
      dbfId: 9001,
      name: '核心奥秘',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'DAL_SECRET',
      dbfId: 9002,
      name: '达拉然奥秘',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'DALARAN',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ];
}

function fixtureLines(formatType: string): string[] {
  return [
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
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G(`FormatType=${formatType}`),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_120',
    ),
    P('    tag=ZONE value=HAND'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function playSecretAndIds(formatType: string): string[] {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(formatType), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  return vm.candidates.map((c) => c.cardId).sort();
}

test('secret pool: standard excludes wild-only sets', () => {
  assert.deepEqual(playSecretAndIds('FT_STANDARD'), ['CORE_SECRET']);
});

test('secret pool: wild includes all sets', () => {
  assert.deepEqual(playSecretAndIds('FT_WILD'), ['CORE_SECRET', 'DAL_SECRET']);
});

test('secret pool: CORE 复刻候选经归一化命中基础 id 规则（CORE_CS3_016 → 清算 CS3_016）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'CORE_CS3_016',
      dbfId: 999001,
      name: '清算',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines('FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const reck = () => tracker.secretVM()!.candidates.find((c) => c.cardId === 'CORE_CS3_016')!;
  assert.equal(reck().possible, true);

  // 我方随从对敌方英雄单次 4 伤且存活；下一动作边界落账
  const atk = (dmg: string[]) =>
    tracker.feedPower(
      [
        P(
          'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
        ),
        ...dmg,
        P('BLOCK_END'),
      ],
      false,
    );
  atk([P('TAG_CHANGE Entity=11 tag=DAMAGE value=4')]);
  atk([]);
  assert.equal(reck().possible, false, '规则表按基础 id（CS3_016）命中 CORE 复刻候选');
});
