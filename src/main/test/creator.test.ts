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

/** 场上已知创建者实体，再 FULL_ENTITY 生成一张带 CREATOR 的对手手牌 */
function fixtureWithCreator(): string[] {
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
    // 对手场上创建者（已知 cardId）
    ...fullEntity(50, 'EX1_015', 'PLAY', 2, 'MINION'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    // 带 CREATOR 的生成牌进对手手牌（cardId 为空，模拟未知生成）
    P('FULL_ENTITY - Creating ID=60 CardID='),
    P('    tag=ZONE value=HAND'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=CREATOR value=50'),
    // 关闭 pending：无 CREATOR 的生成牌对照
    P('FULL_ENTITY - Creating ID=61 CardID=EX1_012'),
    P('    tag=ZONE value=HAND'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
  ];
}

test('tracker: creatorCardId from CREATOR tag on opp hand created cards', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'EX1_015', dbfId: 15, name: '工程师学徒', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
    { id: 'EX1_012', dbfId: 12, name: '血法师萨尔诺斯', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithCreator(), false);

  const hand = tracker.oppVM().hand;
  assert.equal(hand.length, 2);

  const withCreator = hand.find((h) => !h.cardId);
  assert.ok(withCreator);
  assert.equal(withCreator.origin, 'created');
  assert.equal(withCreator.creatorCardId, 'EX1_015');
  assert.equal(withCreator.creatorName, '工程师学徒');

  const noCreator = hand.find((h) => h.cardId === 'EX1_012');
  assert.ok(noCreator);
  assert.equal(noCreator.origin, 'created');
  assert.equal(noCreator.creatorCardId, undefined);
  assert.equal(noCreator.creatorName, undefined);
});
