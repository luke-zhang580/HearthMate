import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  fullEntity,
  G,
  gameHeader,
  minimalGameHeader,
  mulliganToTurn1,
  P,
  rankedGameInfo,
} from './fixtures/powerLog';

/** 对手起手 3、调度换 1、第 2 回合暗抽 1、生成 1、打出 1 */
function fixtureLines(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(33, '', 'DECK', 2, 'INVALID'),
    ...rankedGameInfo(),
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
    ...gameHeader({ heroEntity: false }),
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

/** 场上已知创建者实体，再 FULL_ENTITY 生成一张带 CREATOR 的对手手牌 */
function fixtureWithCreator(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    // 对手场上创建者（已知 cardId）
    ...fullEntity(50, 'EX1_015', 'PLAY', 2, 'MINION'),
    ...rankedGameInfo(),
    ...mulliganToTurn1(),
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
    {
      id: 'EX1_012',
      dbfId: 12,
      name: '血法师萨尔诺斯',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
    },
    { id: 'EX1_015t', dbfId: 16, name: '零件', cost: 1, type: 'MINION', cardClass: 'NEUTRAL' },
  ]);
  db.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { EX1_015: ['EX1_015t'] },
    groups: {},
  });
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithCreator(), false);

  const hand = tracker.oppVM().hand;
  assert.equal(hand.length, 2);

  const withCreator = hand.find((h) => !h.cardId);
  assert.ok(withCreator);
  assert.equal(withCreator.origin, 'created');
  assert.equal(withCreator.creatorCardId, 'EX1_015');
  assert.equal(withCreator.creatorName, '工程师学徒');
  assert.ok(withCreator.possibleCards?.some((c) => c.cardId === 'EX1_015t'));

  const noCreator = hand.find((h) => h.cardId === 'EX1_012');
  assert.ok(noCreator);
  assert.equal(noCreator.origin, 'created');
  assert.equal(noCreator.creatorCardId, undefined);
  assert.equal(noCreator.creatorName, undefined);
});

test('未知生成牌：创建者无 related 时回退已知牌兄弟池；未知手牌机制取自可能牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'SRC1', dbfId: 1, name: '空来源', cost: 2, type: 'SPELL' },
    { id: 'TOK1', dbfId: 2, name: '嘲讽衍生', cost: 1, type: 'MINION', mechanics: ['TAUNT'] },
    { id: 'TOK2', dbfId: 3, name: '突袭衍生', cost: 1, type: 'MINION', mechanics: ['RUSH'] },
  ]);
  db.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { SRC1: ['TOK1', 'TOK2'], TOK1: ['TOK2'] },
    groups: {},
  });
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    fixtureWithCreator().map((l) => l.replaceAll('EX1_015', 'SRC1')),
    false,
  );
  const unknown = tracker.oppVM().hand.find((h) => !h.cardId);
  assert.ok(unknown);
  assert.equal(unknown!.creatorCardId, 'SRC1');
  assert.ok(unknown!.possibleCards?.some((c) => c.cardId === 'TOK1'));
  assert.equal(unknown!.markers?.includes('TAUNT') ?? false, false);
  assert.equal(unknown!.markers?.includes('RUSH') ?? false, false);

  const dbShared = new CardsDb(os.tmpdir());
  dbShared.loadFromArray([
    { id: 'SRC1', dbfId: 1, name: '空来源', cost: 2, type: 'SPELL' },
    { id: 'TOK1', dbfId: 2, name: '嘲讽甲', cost: 1, type: 'MINION', mechanics: ['TAUNT'] },
    { id: 'TOK2', dbfId: 3, name: '嘲讽乙', cost: 1, type: 'MINION', mechanics: ['TAUNT'] },
  ]);
  dbShared.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { SRC1: ['TOK1', 'TOK2'] },
    groups: {},
  });
  const trackerShared = new Tracker(dbShared, () => defaultSettings('zh-CN'));
  trackerShared.feedPower(
    fixtureWithCreator().map((l) => l.replaceAll('EX1_015', 'SRC1')),
    false,
  );
  const sharedUnknown = trackerShared.oppVM().hand.find((h) => !h.cardId);
  assert.ok(sharedUnknown?.markers?.includes('TAUNT'));

  const db2 = new CardsDb(os.tmpdir());
  db2.loadFromArray([
    { id: 'SRC1', dbfId: 1, name: '空来源', cost: 2, type: 'SPELL' },
    { id: 'TOK1', dbfId: 2, name: '嘲讽衍生', cost: 1, type: 'MINION', mechanics: ['TAUNT'] },
    { id: 'TOK2', dbfId: 3, name: '突袭衍生', cost: 1, type: 'MINION', mechanics: ['RUSH'] },
  ]);
  db2.loadFirestonePack({
    version: '1',
    extractedAt: 1,
    related: { TOK1: ['TOK2'] },
    groups: {},
  });
  const tracker2 = new Tracker(db2, () => defaultSettings('zh-CN'));
  const close = P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION');
  tracker2.feedPower(
    [
      ...minimalGameHeader(),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      ...mulliganToTurn1(),
      ...fullEntity(50, 'SRC1', 'PLAY', 2, 'SPELL'),
      ...fullEntity(70, 'TOK1', 'PLAY', 2, 'MINION', ['tag=CREATOR value=50']),
      close,
    ],
    false,
  );
  const tok = tracker2.oppVM().summoned.find((s) => s.cardId === 'TOK1');
  assert.ok(tok);
  assert.equal(tok!.creatorCardId, 'SRC1');
  assert.ok(tok!.possibleCards?.some((c) => c.cardId === 'TOK2'));
  assert.ok(tok!.markers?.includes('TAUNT'));
});
