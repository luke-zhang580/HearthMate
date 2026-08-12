import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);

function fullEntity(id: number, cardId: string, zone: string, controller: number, cardType: string): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

/** 开局到 MAIN_READY + TURN=1 + 我方当前玩家 */
function fixtureHeader(): string[] {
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
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'HAND', 2, 'INVALID'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    ...fullEntity(41, 'CS2_121', 'PLAY', 2, 'MINION'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 调度抽牌（不应计入 myCardsDrawn）
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CS2_029', dbfId: 1001, name: '火球术', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
    { id: 'CS2_023', dbfId: 1002, name: '奥术智慧', cost: 3, type: 'SPELL', spellSchool: 'ARCANE' },
    { id: 'CS2_062', dbfId: 1003, name: '地狱烈焰', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
    { id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' },
    { id: 'CS2_121', dbfId: 2002, name: '霜狼步兵', cost: 2, type: 'MINION' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  ]);
  return new Tracker(db, () => defaultSettings('zh-CN'));
}

test('counters: FATIGUE tag → countersVM fatigue', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=Me#123 tag=FATIGUE value=2'),
      P('TAG_CHANGE Entity=3 tag=FATIGUE value=1'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myFatigue, 2);
  assert.equal(c!.oppFatigue, 1);
});

test('counters: minion PLAY→GRAVEYARD both sides', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD '),
      P('TAG_CHANGE Entity=[entityName=霜狼步兵 id=41 zone=PLAY zonePos=1 cardId=CS2_121 player=2] tag=ZONE value=GRAVEYARD '),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myMinionsDied, 1);
  assert.equal(c!.oppMinionsDied, 1);
});

test('counters: spell schools on play (mine + opp)', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 我打出火球
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P('TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY '),
      P('BLOCK_END'),
      // 对手打出奥术智慧
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_023',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.deepEqual(c!.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
  assert.deepEqual(c!.oppSpellSchools, [{ school: 'ARCANE', count: 1 }]);
});

test('counters: DECK→HAND draws exclude mulligan', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 对局中正常抽牌（实体 21）
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_062',
      ),
      P('    tag=ZONE value=HAND'),
      // SHOW 块内的 zone 变化在块结束时才发出，补一行触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  // fixtureHeader 里有一次调度抽牌不计，此处仅计 1
  assert.equal(c!.myCardsDrawn, 1);
});
