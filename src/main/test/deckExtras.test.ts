import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { emptyGame, powerCatchupFinal, shouldPersistMatch, Tracker } from '../tracker';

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

function makeCode(opts: {
  heroes: number[];
  x1?: number[];
  sideboard1?: [number, number][];
}): string {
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
    {
      id: 'ETC_080',
      dbfId: 90749,
      name: '乐队经理精英牛头人酋长',
      cost: 4,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'CORE_ETC_080',
      dbfId: 999,
      name: '乐队经理精英牛头人酋长',
      cost: 4,
      type: 'MINION',
      collectible: true,
    },
    { id: 'M1', dbfId: 201, name: '乐队成员甲', cost: 3, type: 'MINION', collectible: true },
    { id: 'M2', dbfId: 202, name: '乐队成员乙', cost: 5, type: 'SPELL', collectible: true },
    {
      id: 'REV_246',
      dbfId: 77298,
      name: '神秘访客',
      cost: 2,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: true,
    },
    { id: 'OPPX', dbfId: 555, name: '敌方复制X', cost: 3, type: 'MINION', cardClass: 'MAGE' },
    { id: 'OPPY', dbfId: 556, name: '敌方复制Y', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'OPPZ', dbfId: 557, name: '敌方复制Z', cost: 5, type: 'MINION', cardClass: 'PALADIN' },
    { id: 'STOLE1', dbfId: 558, name: '偷来的牌', cost: 1, type: 'MINION', cardClass: 'MAGE' },
    {
      id: 'JAIL_430',
      dbfId: 126055,
      name: '裂魂者阿扎莉娜',
      cost: 7,
      type: 'MINION',
      cardClass: 'PRIEST',
    },
    // 死亡骑士符文卡（runeCost 聚合测试）
    {
      id: 'RLK_B1',
      dbfId: 701,
      name: '鲜血符文卡',
      cost: 2,
      type: 'MINION',
      cardClass: 'DEATHKNIGHT',
      collectible: true,
      runeCost: { blood: 1, frost: 0, unholy: 0 },
    },
    {
      id: 'RLK_F2',
      dbfId: 702,
      name: '双霜符文卡',
      cost: 3,
      type: 'SPELL',
      cardClass: 'DEATHKNIGHT',
      collectible: true,
      runeCost: { blood: 0, frost: 2, unholy: 0 },
    },
    {
      id: 'RLK_U1',
      dbfId: 703,
      name: '邪恶符文卡',
      cost: 4,
      type: 'MINION',
      cardClass: 'DEATHKNIGHT',
      collectible: true,
      runeCost: { blood: 0, frost: 0, unholy: 1 },
    },
    {
      id: 'RLK_F1',
      dbfId: 704,
      name: '单霜符文卡',
      cost: 1,
      type: 'SPELL',
      cardClass: 'DEATHKNIGHT',
      collectible: true,
      runeCost: { blood: 0, frost: 1, unholy: 0 },
    },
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=OPPX',
      ),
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=22 zone=DECK zonePos=0 cardId= player=1] CardID=OPPY',
      ),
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
    [
      P(
        'TAG_CHANGE Entity=[entityName=敌方复制Y id=22 zone=DECK zonePos=0 cardId=OPPY player=1] tag=ZONE value=HAND ',
      ),
    ],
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
    [
      ...fullEntity(60, 'STOLE1', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=甲 id=20 zone=HAND zonePos=1 cardId= player=1] CardID=A1',
      ),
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=乙 id=21 zone=DECK zonePos=1 cardId= player=1] CardID=B2',
      ),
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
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
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=21 zone=DECK zonePos=0 cardId=A1 player=1] tag=ZONE value=HAND ',
      ),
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
    [
      P(
        'TAG_CHANGE Entity=[entityName=敌方复制X id=21 zone=DECK zonePos=0 cardId=OPPX player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.createdCards.length, 0);
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1);
  const dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'OPPX'));
});

test('对局中导入卡组：remaining 按已打出/在手牌重算，不回满编', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  // 无卡组开局：抽到 A1 并打出，再抽 B2 留在手上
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
      // 抽 A1
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
      P('    tag=ZONE value=HAND'),
      // 打出 A1
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=一费仔 id=20 zone=HAND zonePos=1 cardId=A1 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=20 zone=HAND zonePos=1 cardId=A1 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      // 抽 B2（留在手上）
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=B2',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().inGame, true);

  // 对局中导入（用户纠错）：不得回满编
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102] })), null);
  const deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 0, '已打出的 A1 不应回满');
  assert.equal(deck.cards.find((c) => c.cardId === 'B2')?.remaining, 0, '已抽在手的 B2 不应回满');
});

test('对局中导入卡组：弃掉的牌一并扣减（recompute 含 discarded）', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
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
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 抽 A1
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
      P('    tag=ZONE value=HAND'),
      // 弃掉 A1（HAND→GRAVEYARD，非打出）
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=20 zone=HAND zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  // 弃牌后才导入（用户纠错）：discarded 也要按 cardId 扣，不得回满编
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102] })), null);
  const deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 0, '被弃的 A1 不回满');
  assert.equal(deck.cards.find((c) => c.cardId === 'B2')?.remaining, 1);
});

test('延迟揭示的获得牌洗回：不上抬 remaining、记入获得', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode({ heroes: [930], x1: [101] })); // 卡组仅 1x A1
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
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 我自己的 A1 被抽走 → remaining 0
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
      P('    tag=ZONE value=HAND'),
      // 对局中隐藏获得一张牌入手（无 cardId：如对手效果塞牌）
      ...fullEntity(60, '', 'HAND', 1, 'INVALID'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 0);

  // 延迟揭示：独立 SHOW 块补 cardId（zone 不变，同名 A1）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=60 zone=HAND zonePos=2 cardId= player=1] CardID=A1',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  // 洗回牌库：不得把卡组条目加回（这张是获得的同名牌）
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=60 zone=HAND zonePos=2 cardId=A1 player=1] tag=ZONE value=DECK ',
      ),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(
    deck.cards.find((c) => c.cardId === 'A1')?.remaining,
    0,
    '洗回的是获得牌，remaining 不上抬',
  );
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['A1'],
    '记入获得列表',
  );
});

/** 完整走完一局（带名字与结果），gameType 可指定 */
function fullGameLines(gameType: string): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G(`GameType=${gameType}`),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('乱斗守卫：无新排队卡组的 GT_TAVERNBRAWL 不沿用上一局 lastQueued', () => {
  const CODE = makeCode({ heroes: [930], x1: [101, 102] });
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const recorded: Record<string, unknown>[] = [];
  tracker.onMatch = (m) => recorded.push(m as unknown as Record<string, unknown>);

  // 排队（Decks.log）→ 天梯第一局正常绑定并记录卡组码
  tracker.feedDecks([
    'I 12:00:00.0000000 Finding Game With Deck:',
    'I 12:00:00.0000000 ### 天梯卡组',
    'I 12:00:00.0000000 # Deck ID: 111',
    `I 12:00:00.0000000 ${CODE}`,
  ]);
  assert.ok(tracker.deckVM(), '排队后绑定卡组');
  tracker.feedPower(fullGameLines('GT_RANKED'), false);
  assert.equal(recorded.length, 1);
  assert.equal(recorded[0].deckCode, CODE);

  // 第二局乱斗：没有新的排队事件 → 不自动绑定 lastQueued（乱斗未知卡组）
  tracker.feedPower(fullGameLines('GT_TAVERNBRAWL'), false);
  assert.equal(recorded.length, 2);
  assert.equal(recorded[1].gameType, 'GT_TAVERNBRAWL');
  assert.equal(recorded[1].deckCode, undefined, '乱斗战绩不得挂上一局卡组');

  // 有新的排队事件（自组卡乱斗）→ 正常绑定
  tracker.feedDecks([
    'I 12:10:00.0000000 Finding Game With Deck:',
    'I 12:10:00.0000000 ### 乱斗自组卡',
    'I 12:10:00.0000000 # Deck ID: 222',
    `I 12:10:00.0000000 ${CODE}`,
  ]);
  tracker.feedPower(fullGameLines('GT_TAVERNBRAWL'), false);
  assert.equal(recorded.length, 3);
  assert.equal(recorded[2].deckCode, CODE, '本局新排队的乱斗卡组保留');
});

test('竞技场隐藏奥秘来源不明时与乱斗均按狂野并集（不信 FT_STANDARD）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: 'Garrosh',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: 'Jaina',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'CORE_SEC1',
      dbfId: 9001,
      name: '标准奥秘',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'OLD_SEC1',
      dbfId: 9002,
      name: '狂野奥秘',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'DALARAN',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'REV_SEC1',
      dbfId: 9003,
      name: '纳斯利亚堡奥秘',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'REVENDRETH',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ]);
  for (const gt of ['GT_UNDERGROUND_ARENA', 'GT_ARENA', 'GT_TAVERNBRAWL']) {
    const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
    tracker.feedPower(
      [
        P('CREATE_GAME'),
        P('    GameEntity EntityID=1'),
        P('        tag=CARDTYPE value=GAME'),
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
        G('BuildNumber=248348'),
        G(`GameType=${gt}`),
        G('FormatType=FT_STANDARD'),
        G('PlayerID=1, PlayerName=Me#123'),
        G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
        P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
        P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
        P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
        // 对手盖下隐藏奥秘
        P('FULL_ENTITY - Creating ID=50 CardID='),
        P('    tag=ZONE value=SECRET'),
        P('    tag=CONTROLLER value=2'),
        P('    tag=CARDTYPE value=SPELL'),
        P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      ],
      false,
    );
    const vm = tracker.secretVM();
    assert.ok(vm, `${gt} secretVM 非空`);
    const ids = vm!.candidates.map((c) => c.cardId).sort();
    assert.deepEqual(ids, ['CORE_SEC1', 'OLD_SEC1', 'REV_SEC1'], `${gt} 应使用对应合法牌池`);
  }
});

test('获得的同名牌洗回牌库：计入获得牌、remaining 不超过 initial', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode({ heroes: [930], x1: [101] })); // 卡组仅 1x A1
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
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 我自己的 A1 被抽走 → remaining 0
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
      P('    tag=ZONE value=HAND'),
      // 对局中获得一张同名 A1（发现/复制，CREATED→HAND）
      ...fullEntity(60, 'A1', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 0);

  // 获得的 A1 洗回我的牌库：不得把 remaining 加回（那不是卡组原牌），记入获得列表
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=60 zone=HAND zonePos=1 cardId=A1 player=1] tag=ZONE value=DECK ',
      ),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(
    deck.cards.find((c) => c.cardId === 'A1')?.remaining,
    0,
    '洗回的是获得牌，不恢复卡组条目',
  );
  assert.deepEqual(
    deck.createdCards.map((c) => c.cardId),
    ['A1'],
  );

  // 原始牌被打出后回手仍保留实体来源；再次洗回不得被误判成“获得牌”。
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=20 zone=HAND zonePos=1 cardId=A1 player=1] tag=ZONE value=PLAY ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=20 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );

  // 我自己的 A1（手上那张）洗回 → 恢复计数但不超过 initial
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=一费仔 id=20 zone=HAND zonePos=1 cardId=A1 player=1] tag=ZONE value=DECK ',
      ),
    ],
    false,
  );
  deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((c) => c.cardId === 'A1')?.remaining, 1, '本人的牌洗回恢复');
  tracker.resetSession();
});

test('DeckVM.runes: DK 符文槽=各卡 runeCost 分量最大值（非求和，备牌区计入）', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  // 主卡组：blood1 + frost2 + frost1（frost 取 max=2 而非求和 3）；
  // 备牌区（ETC 乐队）塞一张 unholy1，同样计入符文槽
  assert.equal(
    tracker.importDeck(
      makeCode({
        heroes: [930],
        x1: [701, 702, 704, 90749],
        sideboard1: [[703, 90749]],
      }),
    ),
    null,
  );
  const deck = tracker.deckVM()!;
  assert.deepEqual(deck.runes, { blood: 1, frost: 2, unholy: 1 });
});

test('DeckVM.runes: 非 DK / 无符文卡组不设字段', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102] })), null);
  const deck = tracker.deckVM()!;
  assert.ok(!('runes' in deck), '无符文需求时字段缺省');
});

test('原始牌变形后回库再离库：新身份按生成牌完成一个独立 debit 周期', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(DECK_CODE), null);
  tracker.feedPower(gameHeader(), false);
  const onPower = (tracker as unknown as { onPower: (event: unknown) => void }).onPower.bind(
    tracker,
  );
  const zone = (from: string, to: string, cardId: string) =>
    onPower({
      type: 'zone',
      entityId: 200,
      cardId,
      from,
      to,
      controller: 1,
      fromController: 1,
      duringMulligan: false,
      setupPhase: false,
      premium: 0,
    });

  zone('DECK', 'HAND', 'A1');
  onPower({
    type: 'reveal',
    entityId: 200,
    cardId: 'B2',
    controller: 1,
    zone: 'HAND',
    premium: 0,
  });
  zone('HAND', 'DECK', 'B2');
  let deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((card) => card.cardId === 'A1')!.remaining, 0);
  assert.equal(deck.createdCards.find((card) => card.cardId === 'B2')?.count, 1);

  zone('DECK', 'HAND', 'B2');
  deck = tracker.deckVM()!;
  assert.equal(deck.cards.find((card) => card.cardId === 'A1')!.remaining, 0);
  assert.equal(
    deck.createdCards.find((card) => card.cardId === 'B2'),
    undefined,
  );
});

test('shouldPersistMatch: 仅 GT_VS_FRIEND 受 recordFriendlyMatches 控制', () => {
  assert.equal(
    shouldPersistMatch({ gameType: 'GT_VS_FRIEND' }, { recordFriendlyMatches: false }),
    false,
  );
  assert.equal(
    shouldPersistMatch({ gameType: 'GT_VS_FRIEND' }, { recordFriendlyMatches: true }),
    true,
  );
  assert.equal(
    shouldPersistMatch({ gameType: 'GT_RANKED' }, { recordFriendlyMatches: false }),
    true,
  );
  // gameType 缺失（旧日志/异常局）不误伤
  assert.equal(shouldPersistMatch({}, { recordFriendlyMatches: false }), true);
  assert.equal(powerCatchupFinal(undefined), true);
  assert.equal(powerCatchupFinal(true), true);
  assert.equal(powerCatchupFinal(false), false);
  assert.deepEqual(emptyGame(false), {
    inGame: false,
    turn: 0,
    myTurn: false,
    myThinkSec: 0,
    oppThinkSec: 0,
  });
  assert.equal(emptyGame(true).inGame, true);
});

test('好友局开关：onMatch 落库过滤（main.ts 回调同款逻辑）', () => {
  const s = { ...defaultSettings('zh-CN'), recordFriendlyMatches: false };
  const tracker = new Tracker(makeDb(), () => s);
  const persisted: string[] = [];
  // 复刻 main.ts tracker.onMatch：shouldPersistMatch 为 false 时跳过 append
  tracker.onMatch = (m) => {
    if (!shouldPersistMatch(m, s)) return;
    persisted.push(m.gameType ?? '');
  };

  tracker.feedPower(fullGameLines('GT_VS_FRIEND'), false);
  assert.equal(persisted.length, 0, '开关关闭：好友局不落库');

  tracker.feedPower(fullGameLines('GT_RANKED'), false);
  assert.deepEqual(persisted, ['GT_RANKED'], '天梯不受开关影响');

  s.recordFriendlyMatches = true;
  tracker.feedPower(fullGameLines('GT_VS_FRIEND'), false);
  assert.deepEqual(persisted, ['GT_RANKED', 'GT_VS_FRIEND'], '开关打开：好友局恢复落库');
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=70 zone=DECK zonePos=0 cardId= player=1] CardID=OPPZ',
      ),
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
