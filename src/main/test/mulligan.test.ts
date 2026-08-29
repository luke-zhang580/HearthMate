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
    {
      id: 'A1',
      dbfId: 101,
      name: '甲卡',
      cost: 1,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'B2',
      dbfId: 102,
      name: '乙卡',
      cost: 2,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'C3',
      dbfId: 103,
      name: '丙卡',
      cost: 3,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'D4',
      dbfId: 104,
      name: '丁卡',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'E5',
      dbfId: 105,
      name: '戊卡',
      cost: 5,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
    { id: 'GAME_005', dbfId: 1746, name: '幸运币', cost: 0, type: 'SPELL', cardClass: 'NEUTRAL' },
  ]);
  return db;
}

function showToHand(id: number, cardId: string, player: number): string[] {
  return [
    P(
      `SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=${id} zone=DECK zonePos=0 cardId= player=${player}] CardID=${cardId}`,
    ),
    P('    tag=ZONE value=HAND'),
  ];
}

function zoneToDeck(id: number, cardId: string, player: number): string {
  return P(
    `TAG_CHANGE Entity=[entityName=X id=${id} zone=HAND zonePos=1 cardId=${cardId} player=${player}] tag=ZONE value=DECK `,
  );
}

function header(deckIds: number[]): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...deckIds.flatMap((id) => fullEntity(id, '', 'DECK', 1, 'INVALID')),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
  ];
}

function rem(tracker: Tracker, cardId: string): number {
  return tracker.deckVM()?.cards.find((c) => c.cardId === cardId)?.remaining ?? -1;
}

function mullIds(tracker: Tracker): string[] {
  return tracker.deckVM()?.mulliganHand?.map((c) => c.cardId) ?? [];
}

test('我方调度：0 换，抽到的牌 remaining 扣减且不恢复', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.equal(rem(tracker, 'A1'), 0);
  assert.equal(rem(tracker, 'B2'), 0);
  assert.equal(rem(tracker, 'C3'), 0);
  assert.equal(rem(tracker, 'D4'), 1);
  assert.equal(rem(tracker, 'E5'), 1);
  assert.equal(tracker.countersVM()?.myCardsDrawn ?? 0, 0);
  assert.equal(tracker.gameVM().coinPlay, 'play');
});

test('我方调度：换 1 张，洗回恢复计数、换入新牌扣减', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      zoneToDeck(20, 'A1', 1),
      ...showToHand(23, 'D4', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.equal(rem(tracker, 'A1'), 1); // 洗回
  assert.equal(rem(tracker, 'B2'), 0);
  assert.equal(rem(tracker, 'C3'), 0);
  assert.equal(rem(tracker, 'D4'), 0); // 换入
  assert.equal(rem(tracker, 'E5'), 1);
});

test('我方调度：全换，洗回的牌计数恢复后再按换入扣减', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      zoneToDeck(20, 'A1', 1),
      zoneToDeck(21, 'B2', 1),
      zoneToDeck(22, 'C3', 1),
      ...showToHand(23, 'D4', 1),
      ...showToHand(24, 'E5', 1),
      ...showToHand(20, 'A1', 1), // 洗回后又抽到
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.equal(rem(tracker, 'A1'), 0);
  assert.equal(rem(tracker, 'B2'), 1);
  assert.equal(rem(tracker, 'C3'), 1);
  assert.equal(rem(tracker, 'D4'), 0);
  assert.equal(rem(tracker, 'E5'), 0);
});

test('对手调度：换 1 张后换入仍标起手，被换走的从手牌移除', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(33, '', 'DECK', 2, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=33 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(opp.mulliganCount, 1);
  assert.equal(opp.hand.length, 3);
  assert.equal(opp.hand.filter((h) => h.origin === 'start').length, 3);
  assert.ok(!opp.hand.some((h) => h.turn > 1));
});

test('对手调度：0 换 / 全换', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const base = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
  ];

  tracker.feedPower([...base, P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY')], false);
  assert.equal(tracker.oppVM().mulliganCount, 0);
  assert.equal(tracker.oppVM().hand.length, 3);
  assert.equal(tracker.oppVM().hand.filter((h) => h.origin === 'start').length, 3);

  // 全换：同一 tracker 新开一局
  tracker.feedPower(
    [
      ...base,
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(opp.mulliganCount, 3);
  assert.equal(opp.hand.length, 3);
  assert.equal(opp.hand.filter((h) => h.origin === 'start').length, 3);
});

test('对手后手：4 张起手 + 幸运币（金币标 created）', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(33, '', 'DECK', 2, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=33 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      ...fullEntity(40, 'GAME_005', 'HAND', 2, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(opp.mulliganCount, 0);
  assert.equal(opp.hand.length, 5);
  assert.equal(opp.hand.filter((h) => h.origin === 'start').length, 4);
  const coin = opp.hand.find((h) => h.cardId === 'GAME_005');
  assert.ok(coin);
  assert.equal(coin.origin, 'created');
  assert.equal(coin.name, '幸运币');
});

test('调度助手：起手 4 张 + 幸运币按费用升序列入 mulliganHand', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      ...showToHand(23, 'D4', 1),
      ...fullEntity(40, 'GAME_005', 'HAND', 1, 'SPELL'),
      // 收束 FULL_ENTITY 块，否则 closePending 不会在流末尾触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  const hand = tracker.deckVM()?.mulliganHand;
  assert.ok(hand);
  assert.deepEqual(
    hand.map((c) => c.cardId),
    ['GAME_005', 'A1', 'B2', 'C3', 'D4'],
  );
  assert.equal(hand[0]!.name, '幸运币');
  assert.equal(hand[0]!.cost, 0);
  assert.equal(hand[1]!.name, '甲卡');
  assert.equal(hand[1]!.cost, 1);
  assert.equal(tracker.gameVM().inGame, true);
  assert.ok(tracker.gameVM().turn <= 1);

  // TURN=1 仍属调度期，列表保留
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.deepEqual(mullIds(tracker), ['GAME_005', 'A1', 'B2', 'C3', 'D4']);
  assert.equal(tracker.gameVM().coinPlay, 'coin');
});

test('调度助手：换牌后 mulliganHand 实时更新', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  assert.deepEqual(mullIds(tracker), ['A1', 'B2', 'C3']);

  tracker.feedPower(
    [
      zoneToDeck(20, 'A1', 1),
      ...showToHand(23, 'D4', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  assert.deepEqual(mullIds(tracker), ['B2', 'C3', 'D4']);
  assert.ok(!mullIds(tracker).includes('A1'));
});

test('调度助手：先移入手后 SHOW 揭示，mulliganHand 后补 cardId', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] tag=ZONE value=HAND ',
      ),
      ...showToHand(21, 'B2', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  // entity 20 尚无 cardId，物化时跳过
  assert.deepEqual(mullIds(tracker), ['B2']);

  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=HAND zonePos=1 cardId= player=1] CardID=A1',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  assert.deepEqual(mullIds(tracker), ['A1', 'B2']);
});

test('调度助手：TURN>1 后 mulliganHand 消失', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.equal(mullIds(tracker).length, 3);

  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')], false);
  assert.equal(tracker.gameVM().turn, 2);
  assert.equal(tracker.deckVM()?.mulliganHand, undefined);
});

test('调度助手：对局结束 / resetAfterGame 后 mulliganHand 消失', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.postGameClearMs = 60_000;
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      ...showToHand(22, 'C3', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    ],
    false,
  );
  assert.equal(mullIds(tracker).length, 3);

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.deckVM()?.mulliganHand, undefined);

  // CREATE_GAME → resetAfterGame：手牌登记清空
  tracker.feedPower([P('CREATE_GAME')], false);
  assert.equal(tracker.deckVM()?.mulliganHand, undefined);
  tracker.resetSession();
});

test('调度助手：手牌不全不猜先后手；先见到 3 张再出硬币则改判后手', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102, 103, 104, 105]));
  tracker.feedPower(
    [
      ...header([20, 21, 22, 23, 24]),
      ...showToHand(20, 'A1', 1),
      ...showToHand(21, 'B2', 1),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().coinPlay, undefined);

  tracker.feedPower(
    [...showToHand(22, 'C3', 1), P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN')],
    false,
  );
  assert.equal(tracker.gameVM().coinPlay, 'play');

  tracker.feedPower(
    [
      ...fullEntity(40, 'GAME_005', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().coinPlay, 'coin');

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().coinPlay, 'coin');
});
