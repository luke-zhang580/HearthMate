import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { decodeDeckstring } from '../deckstring';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const SAMPLE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

const D = (s: string) => `I 12:00:00.0000000 ${s}`;
const P = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintPower() - ${s}`;
const G = (s: string) => `D 10:00:00.0000000 GameState.DebugPrintGame() - ${s}`;
const LS = (prev: string, cur: string) =>
  `D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${cur}`;

function makeTracker(): Tracker {
  return new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
}

function minimalGameHeader(): string[] {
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
  ];
}

function reconnectHeader(): string[] {
  return [
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=TURN value=7'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=Rival#456'),
  ];
}

test('收藏界面保存卡组（Finished Editing Deck）后立即同步为当前卡组', () => {
  const tracker = makeTracker();
  tracker.feedDecks([
    D('Finished Editing Deck:'),
    D('### 自定义 牧师'),
    D('# Deck ID: 123'),
    D(SAMPLE),
  ]);
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.equal(deck!.name, '自定义 牧师');
  assert.equal(deck!.source, 'auto');
  assert.equal(
    deck!.cards.reduce((s, c) => s + c.initial, 0),
    30,
  );
});

test('登录时的卡组列表（Deck Contents Received）不改变当前卡组', () => {
  const tracker = makeTracker();
  tracker.feedDecks([D('Deck Contents Received:'), D('### 某卡组'), D('# Deck ID: 1'), D(SAMPLE)]);
  assert.equal(tracker.deckVM(), null);
  assert.equal(tracker.decks.lastLibrary?.trigger, 'library');
  assert.equal(tracker.decks.lastLibrary?.name, '某卡组');
});

test('对局中不切换卡组；结束离开战斗场景后清空对局状态并恢复满编', () => {
  const tracker = makeTracker();
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 对局卡组'),
    D('# Deck ID: 2'),
    D(SAMPLE),
  ]);
  tracker.feedLoading([LS('TOURNAMENT', 'GAMEPLAY')]);
  tracker.feedPower(minimalGameHeader(), false);
  assert.equal(tracker.gameVM().inGame, true);
  assert.equal(tracker.deckVM()!.name, '对局卡组');

  // 对局中出现的编辑保存不切换当前卡组
  tracker.feedDecks([
    D('Finished Editing Deck:'),
    D('### 编辑中卡组'),
    D('# Deck ID: 3'),
    D(SAMPLE),
  ]);
  assert.equal(tracker.deckVM()!.name, '对局卡组');

  // 结束对局
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().result, 'WON');

  // 离开战斗场景 → 状态清空，切到最近交互的卡组（刚编辑保存的）
  tracker.feedLoading([LS('GAMEPLAY', 'COLLECTIONMANAGER')]);
  const game = tracker.gameVM();
  assert.equal(game.inGame, false);
  assert.equal(game.result, undefined);
  assert.equal(game.turn, 0);
  assert.equal(tracker.oppVM().played.length, 0);
  const deck = tracker.deckVM();
  assert.ok(deck);
  assert.equal(deck!.name, '编辑中卡组');
  assert.equal(deck!.totalRemaining, 30);
  assert.equal(deck!.handSize, 0);
});

test('崩溃重连合成局：resetSession 后 stale lastQueued 一次性放行，卡组回绑', () => {
  const tracker = makeTracker();
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 断线前卡组'),
    D('# Deck ID: 77'),
    D(SAMPLE),
  ]);
  assert.equal(tracker.deckVM()?.name, '断线前卡组');

  // 炉石崩溃重启：新日志会话（reset）→ 新会话 Decks.log 只有登录收藏列表
  tracker.resetSession();
  tracker.feedDecks([
    D('Deck Contents Received:'),
    D('### 收藏列表卡组'),
    D('# Deck ID: 1'),
    D(SAMPLE),
  ]);
  assert.equal(tracker.deckVM(), null, '重连追赶前不绑定任何卡组');

  // Power.log 无 CREATE_GAME、以实体快照续写 → 合成伪对局开始（synthesized）
  tracker.feedPower(
    [
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=TURN value=7'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#456'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    true,
  );
  assert.equal(tracker.gameVM().inGame, true);
  assert.equal(tracker.deckVM()?.name, '断线前卡组', '重连局回绑断线前排队的卡组');
});

test('崩溃重连合成局保留断线前已知 remaining，不回满卡组', () => {
  const firstDbf = decodeDeckstring(SAMPLE).cards[0]![0];
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'ORIG', dbfId: firstDbf, name: '原始牌', cost: 1, type: 'MINION', collectible: true },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 断线剩余'),
    D('# Deck ID: 78'),
    D(SAMPLE),
  ]);
  tracker.feedPower(minimalGameHeader(), false);
  const before = tracker.deckVM()!.cards.find((c) => c.cardId === 'ORIG')!;
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  onPower({
    type: 'zone',
    entityId: 200,
    cardId: 'ORIG',
    from: 'DECK',
    to: 'HAND',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  const remainingBeforeCrash = tracker.deckVM()!.cards.find((c) => c.cardId === 'ORIG')!.remaining;
  assert.equal(remainingBeforeCrash, before.initial - 1);

  tracker.resetSession();
  tracker.feedPower(
    [
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=TURN value=7'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#456'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    true,
  );
  assert.equal(
    tracker.deckVM()!.cards.find((c) => c.cardId === 'ORIG')!.remaining,
    remainingBeforeCrash,
  );
  onPower({
    type: 'zone',
    entityId: 200,
    cardId: 'ORIG',
    from: 'HAND',
    to: 'DECK',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(tracker.deckVM()!.cards.find((c) => c.cardId === 'ORIG')!.remaining, before.initial);
  assert.equal(tracker.deckVM()!.createdCards.length, 0, '重连后原牌洗回不得误记为生成牌');
  onPower({
    type: 'zone',
    entityId: 200,
    cardId: 'ORIG',
    from: 'DECK',
    to: 'HAND',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(
    tracker.deckVM()!.cards.find((c) => c.cardId === 'ORIG')!.remaining,
    remainingBeforeCrash,
  );
  assert.equal(tracker.deckVM()!.createdCards.length, 0);
});

test('崩溃重连保留隐藏离库挂账，快照揭示后只扣一次', () => {
  const firstDbf = decodeDeckstring(SAMPLE).cards[0]![0];
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'ORIG', dbfId: firstDbf, name: '原始牌', cost: 1, type: 'MINION', collectible: true },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 隐藏离库'),
    D('# Deck ID: 79'),
    D(SAMPLE),
  ]);
  tracker.feedPower(minimalGameHeader(), false);
  const initial = tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.initial;
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  onPower({
    type: 'zone',
    entityId: 300,
    cardId: '',
    from: 'DECK',
    to: 'HAND',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  tracker.resetSession();
  tracker.feedPower(reconnectHeader(), true);
  onPower({ type: 'reveal', entityId: 300, cardId: 'ORIG', controller: 1, zone: 'HAND' });
  assert.equal(
    tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.remaining,
    initial - 1,
  );
});

test('重连快照显示隐藏挂账实体已回库时净变化为零', () => {
  const firstDbf = decodeDeckstring(SAMPLE).cards[0]![0];
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'ORIG', dbfId: firstDbf, name: '原始牌', cost: 1, type: 'MINION', collectible: true },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 隐藏回库'),
    D('# Deck ID: 81'),
    D(SAMPLE),
  ]);
  tracker.feedPower(minimalGameHeader(), false);
  const initial = tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.initial;
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  onPower({
    type: 'zone',
    entityId: 302,
    cardId: '',
    from: 'DECK',
    to: 'HAND',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  tracker.resetSession();
  tracker.feedPower(reconnectHeader(), true);
  onPower({
    type: 'zone',
    entityId: 302,
    cardId: 'ORIG',
    from: 'CREATED',
    to: 'DECK',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.remaining, initial);
  assert.equal(tracker.deckVM()!.createdCards.length, 0);
});

test('重连 FULL_ENTITY 对已在库的变形牌幂等，不重复增加生成牌', () => {
  const firstDbf = decodeDeckstring(SAMPLE).cards[0]![0];
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'ORIG', dbfId: firstDbf, name: '原始牌', cost: 1, type: 'MINION', collectible: true },
    { id: 'NEW', dbfId: 999_001, name: '变形牌', cost: 2, type: 'MINION', collectible: true },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 变形重连'),
    D('# Deck ID: 80'),
    D(SAMPLE),
  ]);
  tracker.feedPower(minimalGameHeader(), false);
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);
  const zone = (from: string, to: string, cardId: string) =>
    onPower({
      type: 'zone',
      entityId: 301,
      cardId,
      from,
      to,
      controller: 1,
      fromController: 1,
      duringMulligan: false,
      setupPhase: false,
      premium: 0,
    });
  zone('DECK', 'HAND', 'ORIG');
  zone('HAND', 'DECK', 'NEW');
  assert.equal(tracker.deckVM()!.createdCards.find((card) => card.cardId === 'NEW')?.count, 1);

  tracker.resetSession();
  tracker.feedPower(reconnectHeader(), true);
  zone('CREATED', 'DECK', 'NEW');
  assert.equal(tracker.deckVM()!.createdCards.find((card) => card.cardId === 'NEW')?.count, 1);
  zone('DECK', 'HAND', 'NEW');
  assert.equal(
    tracker.deckVM()!.createdCards.find((card) => card.cardId === 'NEW'),
    undefined,
  );
});

test('合成快照 CREATED→DECK 身份可见的原始牌不得记入 createdCards', () => {
  const firstDbf = decodeDeckstring(SAMPLE).cards[0]![0];
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'ORIG', dbfId: firstDbf, name: '原始牌', cost: 1, type: 'MINION', collectible: true },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedDecks([
    D('Finding Game With Deck:'),
    D('### 合成原始牌'),
    D('# Deck ID: 83'),
    D(SAMPLE),
  ]);
  tracker.feedPower(minimalGameHeader(), false);
  const initial = tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.remaining;
  const onPower = (tracker as unknown as { onPower: (ev: unknown) => void }).onPower.bind(tracker);

  tracker.resetSession();
  tracker.feedPower(reconnectHeader(), true);
  onPower({
    type: 'zone',
    entityId: 401,
    cardId: 'ORIG',
    from: 'CREATED',
    to: 'DECK',
    controller: 1,
    fromController: 1,
    duringMulligan: false,
    setupPhase: false,
    premium: 0,
    synthesizedSnapshot: true,
  });
  assert.equal(
    tracker.deckVM()!.createdCards.find((card) => card.cardId === 'ORIG'),
    undefined,
    '无 creator 的合成 CREATED→DECK 不得记作获得牌',
  );
  assert.equal(
    tracker.deckVM()!.cards.find((card) => card.cardId === 'ORIG')!.remaining,
    initial,
    '原始牌 remaining 不得被合成快照改写',
  );
  const origins = (
    tracker as unknown as { debugSessions: () => { cs: { myDeckOrigin: Map<number, string> } } }
  ).debugSessions().cs.myDeckOrigin;
  assert.equal(origins.get(401), 'ORIG');
});

test('resetSession 不清 lastQueued.seq，但不把上一会话排队卡组绑到当前卡组', () => {
  const tracker = makeTracker();
  tracker.feedDecks([D('Finding Game With Deck:'), D('### 上一局'), D('# Deck ID: 9'), D(SAMPLE)]);
  assert.equal(tracker.deckVM()?.name, '上一局');
  const seq = tracker.decks.lastQueued?.seq;
  assert.ok(seq && seq > 0);
  tracker.resetSession();
  assert.equal(tracker.decks.lastQueued?.seq, seq, '乱斗守卫仍依赖跨会话 seq');
  assert.equal(tracker.decks.bindableQueued, undefined);
  assert.equal(tracker.deckVM(), null, '换会话不得短暂显示上一局卡组');
  tracker.feedDecks([D('Finding Game With Deck:'), D('### 新排队'), D('# Deck ID: 10'), D(SAMPLE)]);
  assert.equal(tracker.deckVM()?.name, '新排队');
});
