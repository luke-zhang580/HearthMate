import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);
const CLOSE = P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION');

function fullEntity(id: number, cardId: string, zone: string, controller: number, cardType: string): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

function varint(n: number): number[] {
  const out: number[] = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n) b |= 0x80;
    out.push(b);
  } while (n);
  return out;
}

function makeCode(x1: number[]): string {
  const bytes: number[] = [
    0,
    ...varint(1),
    ...varint(2),
    ...varint(1),
    ...varint(930),
    ...varint(x1.length),
    ...x1.flatMap(varint),
    ...varint(0),
    ...varint(0),
  ];
  return Buffer.from(bytes).toString('base64');
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE', collectible: true },
    { id: 'B2', dbfId: 102, name: '乙卡', cost: 2, type: 'MINION', cardClass: 'MAGE', collectible: true },
    { id: 'OPPX', dbfId: 555, name: '对手的牌', cost: 3, type: 'MINION', cardClass: 'MAGE', collectible: true },
    { id: 'WEAP1', dbfId: 600, name: '我的武器', cost: 3, type: 'WEAPON', cardClass: 'ROGUE', collectible: true },
    { id: 'REV_246', dbfId: 77298, name: '神秘访客', cost: 2, type: 'MINION', cardClass: 'ROGUE', collectible: true },
  ]);
  return db;
}

function header(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

test('偷对手手牌：CONTROLLER 翻转（HAND）双向登记与计数', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      // 对手一张暗手牌 + 我一张明手牌
      ...fullEntity(20, '', 'HAND', 2, 'INVALID'),
      ...fullEntity(21, 'A1', 'HAND', 1, 'MINION'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.oppVM().hand.length, 1);
  assert.equal(tracker.oppVM().handSize, 1);
  assert.equal(tracker.deckVM(), null); // 无卡组不影响本测试

  // 我偷走对手那张（揭示 + 换控，同块）
  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=HAND zonePos=0 cardId= player=2] CardID=OPPX'),
      P('    tag=CONTROLLER value=1'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.oppVM().hand.length, 0);
  assert.equal(tracker.oppVM().handSize, 0);
  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'OPPX'));

  // 我的 A1 被换到对手手（独立 TAG_CHANGE 换控）
  tracker.feedPower(
    [P('TAG_CHANGE Entity=[entityName=甲卡 id=21 zone=HAND zonePos=1 cardId=A1 player=1] tag=CONTROLLER value=2 ')],
    false,
  );
  const oh = tracker.oppVM().hand;
  assert.equal(oh.length, 1);
  assert.equal(oh[0].cardId, 'A1');
  assert.equal(oh[0].origin, 'created');
  assert.equal(tracker.oppVM().handSize, 1);
});

test('洗进对手牌库：同块 ZONE+CONTROLLER，卡组条目不受影响', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102]));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(25, 'A1', 'HAND', 1, 'MINION'), // 我手上的 A1（获得）
      ...fullEntity(26, '', 'DECK', 2, 'INVALID'),
      CLOSE,
    ],
    false,
  );
  const before = tracker.deckVM()!;
  assert.equal(before.cards.find((c) => c.cardId === 'A1')?.remaining, 1);

  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=甲卡 id=25 zone=HAND zonePos=1 cardId=A1 player=1] CardID=A1'),
      P('    tag=ZONE value=DECK'),
      P('    tag=CONTROLLER value=2'),
      CLOSE,
    ],
    false,
  );
  const after = tracker.deckVM()!;
  // 我的卡组条目不动（这张洗进的是"对手牌库"），获得列表也不长
  assert.equal(after.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  assert.equal(after.createdCards.length, 0);
  // 对手牌库实时 +1（原 1 张暗牌 + 洗入 1）
  assert.equal(tracker.oppVM().deckCount, 2);
});

test('从对手牌库拉牌到我手：oppEntries 扣减、不计我方抽牌', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [...header(), ...fullEntity(30, '', 'DECK', 2, 'INVALID'), CLOSE],
    false,
  );
  tracker.importOpponentDeck(makeCode([555]));
  assert.equal(tracker.oppVM().deck.find((c) => c.cardId === 'OPPX')?.remaining, 1);

  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=OPPX'),
      P('    tag=ZONE value=HAND'),
      P('    tag=CONTROLLER value=1'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.oppVM().deck.find((c) => c.cardId === 'OPPX')?.remaining, 0);
  const counters = tracker.countersVM();
  assert.equal(counters?.myCardsDrawn ?? 0, 0); // 不是从自己牌库抽的
  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'OPPX'));
});

test('场上武器被换控：持续物换边', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(50, 'WEAP1', 'PLAY', 1, 'WEAPON'), CLOSE], false);
  let eff = tracker.effectsVM();
  assert.equal(eff?.mine.length, 1);
  assert.equal(eff?.opp.length, 0);

  tracker.feedPower(
    [P('TAG_CHANGE Entity=[entityName=我的武器 id=50 zone=PLAY zonePos=0 cardId=WEAP1 player=1] tag=CONTROLLER value=2 ')],
    false,
  );
  eff = tracker.effectsVM();
  assert.equal(eff?.mine.length, 0);
  assert.equal(eff?.opp.length, 1);
});

test('换库（旧版伊露希亚式）：条目不动、计数跟随、换回后一致', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102]));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(60, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(61, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(62, '', 'DECK', 2, 'INVALID'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.deckVM()!.totalRemaining, 2);

  // 整库互换：我的两张 → 对手；对手一张 → 我
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=60 tag=CONTROLLER value=2 '),
      P('TAG_CHANGE Entity=61 tag=CONTROLLER value=2 '),
      P('TAG_CHANGE Entity=62 tag=CONTROLLER value=1 '),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  assert.equal(deck.totalRemaining, 1); // 实时计数跟随
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1); // 条目不被清
  assert.equal(deck.cards.find((c) => c.cardId === 'B2')?.remaining, 1);

  // 换回
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=60 tag=CONTROLLER value=1 '),
      P('TAG_CHANGE Entity=61 tag=CONTROLLER value=1 '),
      P('TAG_CHANGE Entity=62 tag=CONTROLLER value=2 '),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.totalRemaining, 2);
  assert.equal(deck.unknownCount, 0);
  assert.equal(deck.createdCards.length, 0);
});

test('手牌变形（CHANGE_ENTITY）：获得牌身份同步更新', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(70, 'A1', 'HAND', 1, 'MINION'), CLOSE], false);
  let dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'A1'));

  tracker.feedPower(
    [
      P('CHANGE_ENTITY - Updating Entity=[entityName=甲卡 id=70 zone=HAND zonePos=1 cardId=A1 player=1] CardID=B2'),
      CLOSE,
    ],
    false,
  );
  dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'B2'));
  assert.ok(dyn && !dyn.cards.some((c) => c.id === 'A1'));
});
