import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import {
  isUnrecordedGameType,
  isBattlegroundsType,
  bgTagEffectiveHealth,
  MAX_PENDING,
  Tracker,
} from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);
const CLOSE = P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION');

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
      id: 'OPPX',
      dbfId: 555,
      name: '对手的牌',
      cost: 3,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'WEAP1',
      dbfId: 600,
      name: '我的武器',
      cost: 3,
      type: 'WEAPON',
      cardClass: 'ROGUE',
      collectible: true,
    },
    {
      id: 'REV_246',
      dbfId: 77298,
      name: '神秘访客',
      cost: 2,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: true,
    },
    {
      id: 'CS2_029',
      dbfId: 315,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      spellSchool: 'FIRE',
      collectible: true,
    },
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

test('TURN 在 localPlayer 前到达时按原序缓冲并恢复 myTurn', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  onPower({ type: 'gameStart' });
  onPower({ type: 'turn', turn: 3, currentPlayerId: 1 });
  assert.equal(tracker.gameVM().turn, 0, '身份未解析前不得把回合误记成对手回合');
  onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  assert.equal(tracker.gameVM().turn, 3);
  assert.equal(tracker.gameVM().myTurn, true);
});

test('所有 AI/教程模式均禁止写入正式战绩', () => {
  for (const gt of [
    'GT_VS_AI',
    'GT_TUTORIAL',
    'GT_BATTLEGROUNDS_AI',
    'GT_BATTLEGROUNDS_DUO_VS_AI',
    'GT_MERCENARIES_AI_VS_AI',
  ]) {
    assert.equal(isUnrecordedGameType(gt), true, gt);
  }
  assert.equal(isUnrecordedGameType('GT_RANKED'), false);
  assert.equal(isBattlegroundsType('GT_BATTLEGROUNDS'), true);
  assert.equal(isBattlegroundsType('GT_BATTLEGROUNDS_DUO'), true);
  assert.equal(isBattlegroundsType('GT_RANKED'), false);
  assert.equal(isBattlegroundsType(undefined), false);
  assert.equal(bgTagEffectiveHealth(30, 10, 4, true), 24);
  assert.equal(bgTagEffectiveHealth(30, 10, 4, false), undefined);
  assert.equal(bgTagEffectiveHealth(0, 0, 5, true), undefined);
});

test('实时长会话跨日时日志时钟锚到当前日期而非会话首日 mtime', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const raw = tracker as unknown as {
    catchup: boolean;
    logSessionAnchorTs: number;
    logTimestamp: (time: string) => number | undefined;
  };
  raw.catchup = false;
  raw.logSessionAnchorTs = new Date(2026, 7, 13, 18, 0, 0).getTime();
  const originalNow = Date.now;
  Date.now = () => new Date(2026, 7, 14, 14, 30, 0).getTime();
  try {
    assert.equal(raw.logTimestamp('14:00:00.0000000'), new Date(2026, 7, 14, 14, 0, 0).getTime());
  } finally {
    Date.now = originalNow;
  }
});

test('战绩首次持久化失败后保留完整记录并自动重试', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.matchRetryMs = 1;
  let calls = 0;
  const saved: unknown[] = [];
  tracker.onMatch = (record) => {
    calls++;
    if (calls === 1) throw new Error('mock ENOSPC');
    saved.push(record);
  };
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  onPower({ type: 'gameMeta', gameType: 'GT_RANKED', formatType: 'FT_STANDARD' });
  onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 5,
    localResolved: true,
    logTime: '10:05:00.0000000',
  });
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(calls, 2);
  assert.equal(saved.length, 1);
  tracker.dispose();
});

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
  assert.equal(tracker.deckVM()?.source, 'none');
  assert.ok(tracker.deckVM()?.mulliganHand?.some((c) => c.cardId === 'A1'));

  // 我偷走对手那张（揭示 + 换控，同块）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=HAND zonePos=0 cardId= player=2] CardID=OPPX',
      ),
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
    [
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=21 zone=HAND zonePos=1 cardId=A1 player=1] tag=CONTROLLER value=2 ',
      ),
    ],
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
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=甲卡 id=25 zone=HAND zonePos=1 cardId=A1 player=1] CardID=A1',
      ),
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
  const setup = header();
  setup.splice(
    setup.findIndex((line) => line.includes('tag=STEP value=MAIN_READY')),
    0,
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
  );
  tracker.feedPower([...setup, CLOSE], false);
  tracker.importOpponentDeck(makeCode([555]));
  assert.equal(tracker.oppVM().deck.find((c) => c.cardId === 'OPPX')?.remaining, 1);

  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=OPPX',
      ),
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
    [
      P(
        'TAG_CHANGE Entity=[entityName=我的武器 id=50 zone=PLAY zonePos=0 cardId=WEAP1 player=1] tag=CONTROLLER value=2 ',
      ),
    ],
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

test('精神控制后随从死亡计入新控制者', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(80, 'A1', 'PLAY', 2, 'MINION'), CLOSE], false);
  assert.equal(tracker.countersVM()?.oppMinionsDied ?? 0, 0);
  assert.equal(tracker.countersVM()?.myMinionsDied ?? 0, 0);

  // 我偷走场上随从，随后它阵亡 → 计入我方亡随从
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=80 zone=PLAY zonePos=1 cardId=A1 player=2] tag=CONTROLLER value=1 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=80 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.equal(c?.myMinionsDied, 1);
  assert.equal(c?.oppMinionsDied ?? 0, 0);
});

test('偷来的法术打出计入我方法术学派，不计入抽牌', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(81, 'CS2_029', 'HAND', 2, 'SPELL'), CLOSE], false);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=火球术 id=81 zone=HAND zonePos=1 cardId=CS2_029 player=2] tag=CONTROLLER value=1 ',
      ),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=火球术 id=81 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=火球术 id=81 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.deepEqual(c?.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
  assert.equal(c?.oppSpellSchools.length ?? 0, 0);
  assert.equal(c?.myCardsDrawn ?? 0, 0);
});

test('手牌变形（CHANGE_ENTITY）：获得牌身份同步更新', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(70, 'A1', 'HAND', 1, 'MINION'), CLOSE], false);
  let dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'A1'));

  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=甲卡 id=70 zone=HAND zonePos=1 cardId=A1 player=1] CardID=B2',
      ),
      CLOSE,
    ],
    false,
  );
  dyn = tracker.dynamicRelated('REV_246');
  assert.ok(dyn && dyn.cards.some((c) => c.id === 'B2'));
  assert.ok(dyn && !dyn.cards.some((c) => c.id === 'A1'));
});

test('PLAY 区 CHANGE_ENTITY 同步随从/持续物身份与类型', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(71, 'A1', 'PLAY', 2, 'MINION'), CLOSE], false);
  assert.equal(tracker.boardVM()?.opp[0]?.cardId, 'A1');

  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=甲卡 id=71 zone=PLAY zonePos=1 cardId=A1 player=2] CardID=WEAP1',
      ),
      P('    tag=CARDTYPE value=WEAPON'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.boardVM(), null);
  assert.equal(tracker.effectsVM()?.opp[0]?.cardId, 'WEAP1');

  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=我的武器 id=71 zone=PLAY zonePos=1 cardId=WEAP1 player=2] CardID=B2',
      ),
      P('    tag=CARDTYPE value=MINION'),
      CLOSE,
    ],
    false,
  );
  assert.equal(tracker.effectsVM(), null);
  assert.equal(tracker.boardVM()?.opp[0]?.cardId, 'B2');
});

test('pending 环形缓冲：溢出丢最旧（非丢最新），容量钉在 MAX_PENDING', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
  ];
  const firstId = 100;
  const lastId = 100 + MAX_PENDING + 4;
  for (let id = firstId; id <= lastId; id++) {
    lines.push(
      P(`FULL_ENTITY - Creating ID=${id} CardID=A1`),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
    );
  }
  lines.push(P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'));
  tracker.feedPower(lines, false);
  assert.equal(tracker.debugCollectionSizes().pending, MAX_PENDING);

  // 玩家名到达 → localPlayer 解析 → 回放缓冲。丢的是最旧：最早的入场事件不复存在，
  // 最新的入场事件保留（若误改为丢最新，则断言反转）
  tracker.feedPower(
    [G('PlayerID=1, PlayerName=Me#123'), G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER')],
    false,
  );
  const board = tracker.boardVM();
  assert.ok(board, '回放后场上有随从');
  const ids = new Set(board!.mine.map((m) => m.entityId));
  assert.ok(!ids.has(firstId), '最旧的入场事件已被丢弃');
  assert.ok(ids.has(lastId), '最新的入场事件保留');

  // P3-25：溢出丢事件必须透出 GameVM 警示（本局视图可能不完整），不再只有 console.warn
  assert.equal(tracker.gameVM().pendingOverflow, true, '溢出后 GameVM 必须带 pendingOverflow 警示');

  // 新一局开始（resetAfterGame）后警示清除，不得跨局残留
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().pendingOverflow, undefined, '新一局必须清除上一局的溢出警示');
});

test('pending 未溢出的常规局：GameVM 不带 pendingOverflow 字段', () => {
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
      P('FULL_ENTITY - Creating ID=100 CardID=A1'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
      CLOSE,
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().pendingOverflow, undefined);
});

/** P3-26 乱斗异形夹具：起手超大牌库（80 张隐藏牌）/超大手牌变体 */
function brawlBigDeckLines(gameType: string, deckCards: number, handCards: number): string[] {
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=1'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=2'),
    G(`GameType=${gameType}`),
    G('FormatType=FT_WILD'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
  ];
  let id = 100;
  // 隐藏牌库实体（真实日志形态：无 CardID）
  for (let i = 0; i < deckCards; i++) {
    lines.push(
      P(`FULL_ENTITY - Creating ID=${id++} CardID=`),
      P('    tag=ZONE value=DECK'),
      P('    tag=CONTROLLER value=1'),
    );
  }
  for (let i = 0; i < handCards; i++) {
    lines.push(
      P(`FULL_ENTITY - Creating ID=${id++} CardID=`),
      P('    tag=ZONE value=HAND'),
      P('    tag=CONTROLLER value=1'),
    );
  }
  lines.push(CLOSE);
  return lines;
}

test('乱斗异形防御（P3-26）：80 张起手牌库 → 降级隐藏下一抽概率列，正常模式不误伤', () => {
  // 超大牌库乱斗（如 80 张起手变体）
  const brawl = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  brawl.importDeck(makeCode([101, 102]));
  brawl.feedPower(brawlBigDeckLines('GT_TAVERNBRAWL', 80, 4), false);
  const brawlDeck = brawl.deckVM();
  assert.ok(brawlDeck, '手动导入后 deckVM 非空');
  assert.equal(brawlDeck!.drawOddsUnreliable, true, '超大牌库乱斗必须降级隐藏概率列');
  assert.equal(brawlDeck!.totalRemaining, 80, '实时计数本身保留（clamp 只防负数，不改语义）');

  // 对照 1：同样 80 张但非乱斗 GameType → 不触发（避免正规模式误伤）
  const ranked = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  ranked.importDeck(makeCode([101, 102]));
  ranked.feedPower(brawlBigDeckLines('GT_RANKED', 80, 4), false);
  assert.equal(ranked.deckVM()!.drawOddsUnreliable, undefined, '降级门控仅限 GT_TAVERNBRAWL');

  // 对照 2：正常规模的乱斗（30 张库 / 4 张手）→ 不触发
  const normalBrawl = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  normalBrawl.importDeck(makeCode([101, 102]));
  normalBrawl.feedPower(brawlBigDeckLines('GT_TAVERNBRAWL', 30, 4), false);
  assert.equal(
    normalBrawl.deckVM()!.drawOddsUnreliable,
    undefined,
    '常规计数的乱斗不降级（大量乱斗用标准卡组）',
  );
});

test('乱斗异形防御（P3-26）：超大手牌触发 + 粘性（计数回落后本局不闪回）', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101, 102]));
  // 12 张手牌（>10）触发；牌库保持常规
  tracker.feedPower(brawlBigDeckLines('GT_TAVERNBRAWL', 20, 12), false);
  assert.equal(tracker.deckVM()!.drawOddsUnreliable, true, '超大手牌同样触发降级');
  // 手牌回落到常规区间（移 6 张去 SETASIDE）：标志必须粘住，避免概率列闪烁复现
  const drop: string[] = [];
  for (let id = 120; id < 126; id++) {
    drop.push(P(`TAG_CHANGE Entity=${id} tag=ZONE value=SETASIDE `));
  }
  tracker.feedPower(drop, false);
  assert.equal(tracker.deckVM()!.handSize <= 10, true, '手牌已回落');
  assert.equal(tracker.deckVM()!.drawOddsUnreliable, true, '本局粘性保持，不得闪回概率列');
});

test('卡库就绪前的 dbf 负缓存必须随 refreshNames 失效（防整局毒化逐张扣减）', () => {
  // 空 CardsDb 模拟"首启下载中"
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.importDeck(makeCode([101]));
  const internals = tracker as unknown as {
    entries: Map<number, { remaining: number }>;
    dbfByCardId: Map<string, number | null>;
    dbfOf: (id: string) => number | null;
  };
  // 起始暗牌必须声明在 CREATE_GAME 枚举内（setupPhase），与真实日志一致；
  // 否则会被当作对局中生成牌而走"获得"桶，不触发卡组条目扣减。
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(70, '', 'DECK', 1, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );

  // 卡库未就绪时的查找会把 null 写进记忆化表
  assert.equal(internals.dbfOf('A1'), null);
  assert.equal(internals.dbfByCardId.get('A1'), null);

  // 卡库就绪：refreshNames 必须清掉负缓存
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
  ]);
  tracker.refreshNames();
  assert.equal(internals.dbfByCardId.has('A1'), false, '负缓存必须被清除');

  // 清缓存后同一张牌离库才能命中条目扣减
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=70 zone=DECK zonePos=0 cardId= player=1] CardID=A1',
      ),
      P('    tag=ZONE value=HAND'),
      CLOSE,
    ],
    false,
  );
  assert.equal(internals.entries.get(101)?.remaining, 0, '卡库就绪后离库必须恢复逐张扣减');
});
