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

/* ---------- 本地 deckstring 编码器（与 decodeDeckstring 布局对应，仅测试用） ---------- */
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

function makeCode(opts: { heroes: number[]; x1?: number[]; sideboard1?: [number, number][] }): string {
  const bytes: number[] = [
    0,
    ...varint(1), // version
    ...varint(2), // format
    ...varint(opts.heroes.length),
    ...opts.heroes.flatMap(varint),
    ...varint((opts.x1 ?? []).length),
    ...(opts.x1 ?? []).flatMap(varint),
    ...varint(0), // x2
    ...varint(0), // xN
  ];
  if (opts.sideboard1) {
    bytes.push(...varint(1), ...varint(opts.sideboard1.length));
    for (const [card, owner] of opts.sideboard1) bytes.push(...varint(card), ...varint(owner));
    bytes.push(...varint(0), ...varint(0));
  }
  return Buffer.from(bytes).toString('base64');
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'A1', dbfId: 101, name: '一费仔', cost: 1, type: 'MINION', collectible: true },
    { id: 'B2', dbfId: 102, name: '二费仔', cost: 2, type: 'MINION', collectible: true },
    { id: 'ETC_080', dbfId: 90749, name: '乐队经理精英牛头人酋长', cost: 4, type: 'MINION', collectible: true },
    { id: 'CORE_ETC_080', dbfId: 999, name: '乐队经理精英牛头人酋长', cost: 4, type: 'MINION', collectible: true },
    { id: 'M1', dbfId: 201, name: '乐队成员甲', cost: 3, type: 'MINION', collectible: true },
    { id: 'M2', dbfId: 202, name: '乐队成员乙', cost: 5, type: 'SPELL', collectible: true },
    { id: 'REV_246', dbfId: 77298, name: '神秘访客', cost: 2, type: 'MINION', cardClass: 'ROGUE', collectible: true },
    { id: 'OPPX', dbfId: 555, name: '敌方复制X', cost: 3, type: 'MINION', cardClass: 'MAGE' },
    { id: 'OPPY', dbfId: 556, name: '敌方复制Y', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'OPPZ', dbfId: 557, name: '敌方复制Z', cost: 5, type: 'MINION', cardClass: 'PALADIN' },
    { id: 'STOLE1', dbfId: 558, name: '偷来的牌', cost: 1, type: 'MINION', cardClass: 'MAGE' },
    { id: 'JAIL_430', dbfId: 126055, name: '裂魂者阿扎莉娜', cost: 7, type: 'MINION', cardClass: 'PRIEST' },
  ]);
  return db;
}

const DECK_CODE = makeCode({
  heroes: [930],
  x1: [101, 102, 90749],
  sideboard1: [
    [201, 90749],
    [202, 90749],
  ],
});

function gameHeader(): string[] {
  return [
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
    // 我方 5 张牌库实体：3 张对应卡组码 + 2 张开局生成的敌方复制（身份未知，模拟裂魂者）
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(22, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(23, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(24, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('GameType=GT_UNDERGROUND_ARENA'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

test('sideboard: ETC 乐队从卡组码解析并展示，动态关联可查', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(DECK_CODE), null);

  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.equal(deck.cards.length, 3);
  assert.equal(deck.sideboards.length, 1);
  const sb = deck.sideboards[0];
  assert.equal(sb.ownerCardId, 'ETC_080');
  assert.equal(sb.ownerName, '乐队经理精英牛头人酋长');
  assert.deepEqual(
    sb.cards.map((c) => c.cardId),
    ['M1', 'M2'],
  );

  // 动态关联：直接命中 + 核心系列变体按名字兜底
  const dyn = tracker.dynamicRelated('ETC_080');
  assert.ok(dyn && dyn.kind === 'sideboard');
  assert.equal(dyn.cards.length, 2);
  const dynCore = tracker.dynamicRelated('CORE_ETC_080');
  assert.ok(dynCore && dynCore.kind === 'sideboard');
});

test('unknown deck cards: 裂魂者式开局复制计入未知牌并随抽牌递减', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(DECK_CODE);
  tracker.feedPower(gameHeader(), false);

  // 牌库实时 5 张，卡组码只覆盖 3 张 → 未知 2
  let deck = tracker.deckVM()!;
  assert.equal(deck.totalRemaining, 5);
  assert.equal(deck.unknownCount, 2);

  // 抽到一张未知复制（离开牌库时才揭示身份）→ 未知降为 1
  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=OPPX'),
      P('    tag=ZONE value=HAND'),
      // SHOW 块内的 zone 变化在块结束时才发出，补一行触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.unknownCount, 1);

  // 牌库内揭示（探底式）→ 转入"获得的牌"，未知归零
  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=22 zone=DECK zonePos=0 cardId= player=1] CardID=OPPY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.unknownCount, 0);
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['OPPY'],
  );

  // 已揭示的获得牌被抽走 → 获得列表清空
  tracker.feedPower(
    [P('TAG_CHANGE Entity=[entityName=敌方复制Y id=22 zone=DECK zonePos=0 cardId=OPPY player=1] tag=ZONE value=HAND ')],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.createdCards.length, 0);
  assert.equal(deck.unknownCount, 0);
});

test('REV_246 神秘访客：动态"受影响的牌"含异职业获得牌与未知复制数', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(DECK_CODE);
  tracker.feedPower(gameHeader(), false);

  // 手牌获得一张异职业牌（发现/偷取）；末尾补一行关闭实体定义块
  tracker.feedPower(
    [...fullEntity(60, 'STOLE1', 'HAND', 1, 'MINION'), P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION')],
    false,
  );

  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.kind === 'affected');
  assert.ok(dyn.cards.some((c) => c.id === 'STOLE1'));
  assert.equal(dyn.unknownCount, 2); // 开局两张未知复制尚在牌库
  // 核心系列变体同样命中
  assert.ok(tracker.dynamicRelated('CORE_REV_246'));
});

test('先移区后揭示的抽牌：隐藏离库挂账，揭示时补扣条目', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102] }));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 隐藏移区（独立 TAG_CHANGE，cardId 尚未揭示）
      P('TAG_CHANGE Entity=20 tag=ZONE value=HAND '),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  // 未揭示：条目不动（不知道该扣哪张），实时计数已减
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  assert.equal(deck.totalRemaining, 1);

  // 随后独立 SHOW 块揭示为 A1 → 补扣对应条目
  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=甲 id=20 zone=HAND zonePos=1 cardId= player=1] CardID=A1'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 0);
  assert.equal(deck.unknownCount, 0);

  // 隐藏离库后又隐藏洗回：销账，条目保持不变
  tracker.feedPower([P('TAG_CHANGE Entity=21 tag=ZONE value=HAND ')], false);
  tracker.feedPower([P('TAG_CHANGE Entity=21 tag=ZONE value=DECK ')], false);
  tracker.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=乙 id=21 zone=DECK zonePos=1 cardId= player=1] CardID=B2'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'B2')?.remaining, 1);
});

test('裂魂者镜像内战：同名敌方复制凭 CREATOR_DBID 精确归属', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode({ heroes: [930], x1: [101] })); // 卡组只有一张 A1
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'), // 我自己的 A1
      ...fullEntity(21, '', 'DECK', 1, 'INVALID'), // 裂魂者复制的同名 A1
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      // 复制在牌库内被揭示为同名牌，但带 CREATOR_DBID 指向裂魂者
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=A1'),
      P('    tag=CREATOR_DBID value=126055'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  // 复制记入"获得的牌"，卡组条目不受影响，未知归零
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['A1'],
  );
  assert.equal(deck.unknownCount, 0);

  // 抽走这张复制：扣"获得的牌"而非卡组条目，且计入手牌 foreign
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=[entityName=一费仔 id=21 zone=DECK zonePos=0 cardId=A1 player=1] tag=ZONE value=HAND '),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  assert.equal(deck.createdCards.length, 0);
  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'A1'));
});

test('裂魂者复制在开局 setup 阶段带身份创建：直接列入获得牌', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode({ heroes: [930], x1: [101] }));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'), // 卡组码内的牌（暗）
      // setup 阶段直接以完整身份创建的敌方复制（真实日志行为）
      P('FULL_ENTITY - Creating ID=21 CardID=OPPX'),
      P('    tag=ZONE value=DECK'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
      P('    tag=CREATOR_DBID value=126055'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['OPPX'],
  );
  assert.equal(deck.unknownCount, 0);
  assert.equal(deck.totalRemaining, 2);

  // 抽走复制：获得牌清零、卡组条目不动、计入神秘访客受影响列表
  tracker.feedPower(
    [P('TAG_CHANGE Entity=[entityName=敌方复制X id=21 zone=DECK zonePos=0 cardId=OPPX player=1] tag=ZONE value=HAND ')],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.createdCards.length, 0);
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'OPPX'));
});

test('mid-game 隐藏洗入并入未知牌行，揭示后转正不重复计数', () => {
  const tracker2 = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker2.importDeck(makeCode({ heroes: [930], x1: [101, 102, 90749] }));
  tracker2.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(22, '', 'DECK', 1, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 对局中隐藏洗入一张（如未知牌被洗回）；末尾补一行关闭实体定义块
      ...fullEntity(70, '', 'DECK', 1, 'INVALID'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let deck = tracker2.deckVM()!;
  assert.equal(deck.totalRemaining, 4);
  // createdCards 不出现 '?' 行，未知统一走 unknownCount
  assert.equal(deck.createdCards.length, 0);
  assert.equal(deck.unknownCount, 1);

  // 牌库内揭示这张洗入的牌 → '?' 转正为具名获得牌，总数不变
  tracker2.feedPower(
    [
      P('SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=70 zone=DECK zonePos=0 cardId= player=1] CardID=OPPZ'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  deck = tracker2.deckVM()!;
  assert.equal(deck.unknownCount, 0);
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['OPPZ'],
  );
});
