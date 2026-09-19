/**
 * docs/12 §2.1 的小修回归：L5（标准卡池判定入口）、L6（玩家引用精确匹配）、
 * L8（回收前固化创建者 cardId）、L9（打出序列环形缓冲）、L10（挂起打出改栈）、
 * L11（断线期切场景保留重连快照）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { PowerLogParser, type PowerEvent } from '../hs/powerLog';
import { MAX_PLAY_TIMELINE } from '../trackerCs';
import { fullEntity, gameHeader, P, rankedGameInfo } from './fixtures/powerLog';

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
  { id: 'B2', dbfId: 102, name: '乙卡', cost: 2, type: 'MINION', cardClass: 'MAGE' },
];

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 60_000;
  return tracker;
}

const LS = (prev: string, cur: string): string =>
  `D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${cur}`;

/* ---------------- L6 ---------------- */

test('L6：玩家引用按完整 BattleTag 精确匹配，Bob#1 不再吞掉 Bob#12 的发现', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (ev) => events.push(ev);
  for (const line of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    'D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=Bob#1',
    'D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#12',
    'D 10:00:00.0000000 GameState.DebugPrintEntityChoices() - id=7 Player=Bob#12 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1',
    'D 10:00:00.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=甲卡 id=40 zone=SETASIDE zonePos=0 cardId=A1 player=2]',
    'D 10:00:00.0000000 GameState.DebugPrintEntitiesChosen() - id=7 Player=Bob#12 EntitiesCount=1',
  ]) {
    parser.handleLine(line);
  }
  const discover = events.find((ev) => ev.type === 'discover');
  assert.ok(discover, '必须产生发现事件');
  assert.equal(
    discover.type === 'discover' ? discover.playerId : 0,
    2,
    'Bob#12 的发现不得因子串匹配归给 Bob#1',
  );
});

/* ---------------- L8 ---------------- */

test('L8：实体表回收前把 CREATOR→cardId 固化，衍生牌不丢「由 X 生成」', () => {
  const parser = new PowerLogParser();
  const zones: Extract<PowerEvent, { type: 'zone' }>[] = [];
  parser.onEvent = (ev) => {
    if (ev.type === 'zone') zones.push(ev);
  };
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    // 创建者：进墓地，等待回收
    ...fullEntity(500, 'A1', 'GRAVEYARD', 1, 'MINION'),
    // 它生成的牌：CREATOR 指向 500，入手
    ...fullEntity(9000, 'B2', 'HAND', 1, 'MINION', ['tag=CREATOR value=500']),
  ];
  // 实体表撑过软上限（3000），且这些实体也都进墓地
  for (let i = 0; i < 3200; i++) {
    lines.push(...fullEntity(10_000 + i, 'A1', 'GRAVEYARD', 1, 'MINION'));
  }
  // 跨过回收宽限回合，再靠顶层 BLOCK_END 触发回收
  lines.push(
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
    P(
      'BLOCK_START BlockType=POWER Entity=[entityName=甲卡 id=9000 zone=HAND zonePos=0 cardId=B2 player=1]',
    ),
    P('BLOCK_END'),
  );
  for (const line of lines) parser.handleLine(line);
  const stats = parser.debugStats();
  assert.ok(stats.entities <= 3000, `回收必须发生（实体数 ${stats.entities}）`);

  zones.length = 0;
  parser.handleLine(
    P(
      'TAG_CHANGE Entity=[entityName=乙卡 id=9000 zone=HAND zonePos=0 cardId=B2 player=1] tag=ZONE value=PLAY ',
    ),
  );
  parser.handleLine(P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=1'));
  const played = zones.find((z) => z.entityId === 9000);
  assert.ok(played, '打出事件必须发出');
  assert.equal(played.creatorCardId, 'A1', '创建者已被回收，仍要答得出「由 A1 生成」');
});

/* ---------------- L9 ---------------- */

test('L9：打出序列超限走环形缓冲，保留最近记录并标记 truncated', () => {
  const tracker = makeTracker();
  const ops = (tracker as unknown as { csOps: { noteMatchPlay(s: 'me' | 'opp', c: string): void } })
    .csOps;
  for (let i = 0; i < MAX_PLAY_TIMELINE + 50; i++) ops.noteMatchPlay('me', i < 50 ? 'A1' : 'B2');
  const cs = tracker.debugSessions().cs;
  assert.equal(cs.playTimeline.length, MAX_PLAY_TIMELINE, '长度封顶');
  assert.equal(cs.playTimelineTruncated, true, '丢过最早记录必须留痕');
  assert.equal(
    cs.playTimeline.every((play) => play.cardId === 'B2'),
    true,
    '环形缓冲保住的是最近的 400 条，而不是最早的',
  );
  assert.equal(tracker.gameVM().playTimelineTruncated, true, 'truncated 必须能被 UI 看见');
});

test('L9：未超限时不标 truncated', () => {
  const tracker = makeTracker();
  const ops = (tracker as unknown as { csOps: { noteMatchPlay(s: 'me', c: string): void } }).csOps;
  for (let i = 0; i < 10; i++) ops.noteMatchPlay('me', 'A1');
  assert.equal(tracker.debugSessions().cs.playTimelineTruncated, false);
  assert.equal(tracker.gameVM().playTimelineTruncated, undefined);
});

/* ---------------- L10 ---------------- */

test('L10：嵌套 PLAY 块的挂起区移动改栈，外层那张不再被内层冲掉', () => {
  const parser = new PowerLogParser();
  const zones: Extract<PowerEvent, { type: 'zone' }>[] = [];
  parser.onEvent = (ev) => {
    if (ev.type === 'zone') zones.push(ev);
  };
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ...fullEntity(20, 'A1', 'HAND', 1, 'MINION'),
    ...fullEntity(21, 'B2', 'HAND', 1, 'MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=1'),
  ];
  for (const line of lines) parser.handleLine(line);
  zones.length = 0;
  for (const line of [
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=甲卡 id=20 zone=HAND zonePos=0 cardId=A1 player=1]',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=甲卡 id=20 zone=HAND zonePos=0 cardId=A1 player=1] tag=ZONE value=PLAY ',
    ),
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=乙卡 id=21 zone=HAND zonePos=0 cardId=B2 player=1]',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=乙卡 id=21 zone=HAND zonePos=0 cardId=B2 player=1] tag=ZONE value=PLAY ',
    ),
    P('BLOCK_END'),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(line);
  }
  assert.deepEqual(
    zones.filter((z) => z.to === 'PLAY').map((z) => z.entityId),
    [21, 20],
    '两张都必须发出（内层先结束），不得因单槽覆盖丢掉外层那张',
  );
});

/* ---------------- L11 ---------------- */

test('L11：断线期离开战斗场景（inGame 仍为真）保留重连快照', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...gameHeader(),
      ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
      ...rankedGameInfo(),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=40 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.equal(tracker.debugSessions().cs.game.inGame, true, '前置：对局仍在进行');
  assert.equal(tracker.debugSessions().cs.myMinionsDied, 1);

  tracker.feedLoading([LS('HUB', 'GAMEPLAY')]);
  tracker.feedLoading([LS('GAMEPLAY', 'LOGIN')]);
  const internals = tracker as unknown as { reconnectHistoryState: unknown };
  assert.ok(internals.reconnectHistoryState, '断线切场景必须留下重连快照');
  assert.equal(tracker.debugSessions().cs.myMinionsDied, 0, '当前会话照常清场');
});

test('L11：对局已结束再离场仍按旧口径作废快照', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...gameHeader(),
      ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
      ...rankedGameInfo(),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST'),
      P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON'),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  tracker.dispose();
  assert.equal(tracker.debugSessions().cs.game.inGame, false);
  tracker.feedLoading([LS('HUB', 'GAMEPLAY')]);
  tracker.feedLoading([LS('GAMEPLAY', 'HUB')]);
  const internals = tracker as unknown as { reconnectHistoryState: unknown };
  assert.equal(internals.reconnectHistoryState, null, '打完了就不是断线，快照照常作废');
});

/* ---------------- L5 ---------------- */

test('L5：标准卡池判定收敛到 cardsDb.isStandardSet，生成池按它过滤', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'S1',
      dbfId: 201,
      name: '标准卡',
      cost: 1,
      type: 'MINION',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
    },
    {
      id: 'W1',
      dbfId: 202,
      name: '狂野卡',
      cost: 1,
      type: 'MINION',
      cardClass: 'MAGE',
      set: 'LEGACY',
      collectible: true,
    },
  ]);
  assert.equal(db.isStandardSet('CORE'), true);
  assert.equal(db.isStandardSet('LEGACY'), false);
  assert.equal(db.isStandardSet(undefined), false, 'set 缺失一律不算标准');
  assert.equal(db.standardSets().has('CORE'), true);
  const standard = db.collectiblePool({ type: 'MINION' }, 'standard', 'MAGE').map((c) => c.id);
  assert.deepEqual(standard, ['S1'], '标准池只收白名单系列');
  const wild = db.collectiblePool({ type: 'MINION' }, 'wild', 'MAGE').map((c) => c.id);
  assert.deepEqual(wild.sort(), ['S1', 'W1']);
});
