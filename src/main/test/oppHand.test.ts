import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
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

/** 对手起手 3、调度换 1、第 2 回合暗抽 1、生成 1、打出 1 */
function fixtureLines(): string[] {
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
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(33, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 对手起手 3 张（暗抽进手）
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    // 调度换回 1 张
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    // 第 2 回合：暗抽 1
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=33 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    // 生成 1 张直接进手
    ...fullEntity(40, 'EX1_012', 'HAND', 2, 'MINION'),
    // 打出起手牌 30
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
    ),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_030',
    ),
    P('    tag=ZONE value=PLAY'),
    P('BLOCK_END'),
  ];
}

test('tracker: opponent hand tracking (origin, turn, mulligan, play remove)', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'EX1_012',
      dbfId: 12,
      name: '血法师萨尔诺斯',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
    },
    { id: 'CS2_030', dbfId: 30, name: '冰霜新星', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);

  const opp = tracker.oppVM();
  assert.equal(opp.mulliganCount, 1);
  // 起手 3 − 换 1 + 暗抽 1 + 生成 1 − 打出 1 = 3
  assert.equal(opp.hand.length, 3);

  const byOrigin = (o: string) => opp.hand.filter((h) => h.origin === o);
  assert.equal(byOrigin('start').length, 1); // 31 仍在
  assert.equal(byOrigin('drawn').length, 1); // 33
  assert.equal(byOrigin('created').length, 1); // 40

  const drawn = byOrigin('drawn')[0];
  assert.equal(drawn.turn, 2);
  assert.equal(drawn.cardId, undefined);

  const created = byOrigin('created')[0];
  assert.equal(created.cardId, 'EX1_012');
  assert.equal(created.name, '血法师萨尔诺斯');
  assert.equal(created.cost, 2);

  const start = byOrigin('start')[0];
  assert.ok(start.turn === 0 || start.turn === 1); // 调度阶段原始回合

  // 打出的 30 不应再留在 hand；played 有记录
  assert.ok(!opp.hand.some((h) => h.cardId === 'CS2_030'));
  assert.equal(opp.played.length, 1);
  assert.equal(opp.played[0].cardId, 'CS2_030');
});

test('tracker: reveal marks known card still in hand', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'EX1_007', dbfId: 7, name: '苦痛侍僧', cost: 3, type: 'MINION', cardClass: 'NEUTRAL' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    // 手牌内揭示（zone 仍为 HAND）；末行用于关闭 pending 以发出 reveal
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] CardID=EX1_007',
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
  ];
  tracker.feedPower(lines, false);
  const hand = tracker.oppVM().hand;
  assert.equal(hand.length, 1);
  assert.equal(hand[0].cardId, 'EX1_007');
  assert.equal(hand[0].name, '苦痛侍僧');
  assert.equal(hand[0].cost, 3);
});

test('tracker: ATTACHED 附魔出现在对手手牌 buffs', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'EX1_012',
      dbfId: 12,
      name: '血法师萨尔诺斯',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
    },
    { id: 'CS2_030', dbfId: 30, name: '冰霜新星', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'EX1_009e', dbfId: 13, name: '激怒', cost: 0, type: 'ENCHANTMENT' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...fixtureLines(),
      P('FULL_ENTITY - Creating ID=80 CardID=EX1_009e'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=ENCHANTMENT'),
      P('    tag=ATTACHED value=40'),
    ],
    false,
  );
  const created = tracker.oppVM().hand.find((h) => h.cardId === 'EX1_012');
  assert.ok(created);
  assert.equal(created!.buffs?.[0]?.cardId, 'EX1_009e');
});
