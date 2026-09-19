/**
 * L3 / L4：牌库知识模型（对手牌库已揭示身份的牌、我方牌库顶 / 底已知牌）。
 * 来源覆盖 zone=DECK 揭示、斗蛐蛐 META_DATA、COPIED_FROM_ENTITY_ID、我方洗入、
 * 挖掘 / 置顶引起的 ZONE_POSITION 变化。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { fullEntity, gameHeader, P, rankedGameInfo } from './fixtures/powerLog';
import { makeCode } from './fixtures/deckstring';

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
  { id: 'B2', dbfId: 102, name: '乙卡', cost: 2, type: 'MINION', cardClass: 'MAGE' },
  { id: 'BOMB', dbfId: 103, name: '炸弹', cost: 0, type: 'SPELL', cardClass: 'WARRIOR' },
];

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 60_000;
  return tracker;
}

/** 我方 20/21 在库，对手 60/61 在库（身份未知） */
function opening(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...rankedGameInfo(),
    ...fullEntity(20, 'A1', 'DECK', 1, 'MINION'),
    ...fullEntity(21, 'B2', 'DECK', 1, 'MINION'),
    ...fullEntity(60, '', 'DECK', 2, 'MINION'),
    ...fullEntity(61, '', 'DECK', 2, 'MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

/**
 * 收尾行：解析器的实体定义块要等下一行才 closePending。真实日志永远有后续行，
 * 测试里逐块补一条无害的 TAG_CHANGE，让本块的事件在同一批里发出。
 */
const endBlock = (): string => P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=1');

/** 对手牌库里的实体被揭示身份（SHOW_ENTITY 仍留在 DECK 区） */
function revealInOppDeck(entityId: number, cardId: string): string[] {
  return [
    P(
      `SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=${entityId} zone=DECK zonePos=0 cardId= player=2] CardID=${cardId}`,
    ),
    P('    tag=ZONE value=DECK'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    endBlock(),
  ];
}

function started(): Tracker {
  const tracker = makeTracker();
  assert.equal(tracker.importDeck(makeCode({ heroes: [7], x1: [101, 102] })), null);
  tracker.feedPower(opening(), false);
  return tracker;
}

test('L3：对手牌库内被揭示的牌进入 oppDeckKnown 并上 OppVM.deckKnown', () => {
  const tracker = started();
  tracker.feedPower(revealInOppDeck(60, 'B2'), false);
  const known = tracker.debugSessions().cs.oppDeckKnown;
  assert.equal(known.get(60)?.cardId, 'B2');
  assert.equal(known.get(60)?.source, 'reveal');
  const vm = tracker.oppVM();
  assert.deepEqual(
    vm.deckKnown.map((c) => [c.cardId, c.name, c.source]),
    [['B2', '乙卡', 'reveal']],
  );
  assert.equal(vm.deckKnown[0].position, undefined, '揭示不给位置信息');
});

test('L3：牌离开对手牌库后从已知表销号（模型只描述还在库里的牌）', () => {
  const tracker = started();
  tracker.feedPower(revealInOppDeck(60, 'B2'), false);
  assert.equal(tracker.debugSessions().cs.oppDeckKnown.size, 1);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=乙卡 id=60 zone=DECK zonePos=0 cardId=B2 player=2] tag=ZONE value=HAND ',
      ),
      endBlock(),
    ],
    false,
  );
  assert.equal(tracker.debugSessions().cs.oppDeckKnown.size, 0, '抽走即销号');
  assert.equal(tracker.oppVM().deckKnown.length, 0);
});

test('L3：斗蛐蛐 META_DATA 揭示双方牌库牌，各自记进己方知识模型', () => {
  const tracker = started();
  tracker.feedPower(
    [
      P('META_DATA - Meta=JOUST Data=0 InfoCount=2'),
      P('    Info[0] = [entityName=甲卡 id=20 zone=DECK zonePos=0 cardId=A1 player=1]'),
      P('    Info[1] = [entityName=乙卡 id=61 zone=DECK zonePos=0 cardId=B2 player=2]'),
    ],
    false,
  );
  const cs = tracker.debugSessions().cs;
  assert.equal(cs.myDeckKnown.get(20)?.source, 'joust');
  assert.equal(cs.oppDeckKnown.get(61)?.cardId, 'B2');
  assert.equal(cs.oppDeckKnown.get(61)?.source, 'joust');
});

test('L3：牌库里的复制牌按 COPIED_FROM_ENTITY_ID 反查身份', () => {
  const tracker = started();
  // 对手先被揭示一张，再有一张复制它的牌进对手牌库
  tracker.feedPower(revealInOppDeck(60, 'B2'), false);
  tracker.feedPower(
    [
      ...fullEntity(70, '', 'DECK', 2, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=70 zone=DECK zonePos=0 cardId= player=2] tag=COPIED_FROM_ENTITY_ID value=60 ',
      ),
    ],
    false,
  );
  const known = tracker.debugSessions().cs.oppDeckKnown;
  assert.equal(known.get(70)?.cardId, 'B2');
  assert.equal(known.get(70)?.source, 'copied');
});

test('L3：我方洗进对手牌库的牌（炸弹）身份完全已知', () => {
  const tracker = started();
  tracker.feedPower(
    [
      ...fullEntity(80, 'BOMB', 'PLAY', 1, 'SPELL'),
      // 换控 + 换区同块发生 = 「洗进对手牌库」（fromController 与 controller 不同）
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=炸弹 id=80 zone=PLAY zonePos=0 cardId=BOMB player=1] CardID=BOMB',
      ),
      P('    tag=CONTROLLER value=2'),
      P('    tag=ZONE value=DECK'),
      endBlock(),
    ],
    false,
  );
  const known = tracker.debugSessions().cs.oppDeckKnown;
  assert.equal(known.get(80)?.cardId, 'BOMB');
  assert.equal(known.get(80)?.source, 'shuffledByMe');
});

test('L4：挖掘 / 置顶把已知牌的位置写成牌库顶，并上 DeckVM.topKnown', () => {
  const tracker = started();
  // 挖掘 / 置顶把库内某张牌的位置写成第 1 张；我方牌库牌在自己的日志里本来就带身份
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=乙卡 id=21 zone=DECK zonePos=0 cardId=B2 player=1] tag=ZONE_POSITION value=1 ',
      ),
      endBlock(),
    ],
    false,
  );
  const entry = tracker.debugSessions().cs.myDeckKnown.get(21);
  assert.equal(entry?.position, 'top');
  assert.equal(entry?.source, 'dredge', '位置被效果指定后来源升级为挖掘 / 置顶');
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.deepEqual(
    deck!.topKnown.map((c) => [c.cardId, c.position]),
    [['B2', 'top']],
  );
  assert.equal(deck!.bottomKnown.length, 0);
});

test('L4：牌库底位置按当前牌库张数判定，并上 DeckVM.bottomKnown', () => {
  const tracker = started();
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=NUM_CARDS_IN_DECK value=2'),
      P(
        'TAG_CHANGE Entity=[entityName=乙卡 id=21 zone=DECK zonePos=0 cardId=B2 player=1] tag=ZONE_POSITION value=2 ',
      ),
      endBlock(),
    ],
    false,
  );
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.deepEqual(
    deck!.bottomKnown.map((c) => [c.cardId, c.position]),
    [['B2', 'bottom']],
  );
  assert.equal(deck!.topKnown.length, 0);
});
