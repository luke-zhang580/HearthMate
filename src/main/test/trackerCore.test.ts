/**
 * Tracker 核心的第二批修复回归（T-05 / T-06 / T-07 / T-08 / T-12 / T-14 / T-15 /
 * T-16 / T-17 / T-18 / T-19 / T-20 / T-22 / T-23 / T-24 + L-21 / L-23 / L-28 / L-29）。
 * 每个用例只钉住台账里那条行为，不复制既有面板断言。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { replayDeckHistory, sideboardRemaining } from '../trackerModel';
import type { GraveEntry } from '../trackerModel';
import type { MatchRecord } from '../types';
import { fullEntity, minimalGameHeader, P, rankedGameInfo } from './fixtures/powerLog';
import { makeCode } from './fixtures/deckstring';

type RawPower = { onPower: (ev: unknown) => void };
const raw = (t: Tracker) => t as unknown as RawPower;
const cs = (t: Tracker) => t.debugSessions().cs;

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
  { id: 'B2', dbfId: 102, name: '乙卡', cost: 2, type: 'MINION', cardClass: 'MAGE' },
  { id: 'C3', dbfId: 103, name: '丙卡', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
  { id: 'GAME_005', dbfId: 1746, name: '幸运币', cost: 0, type: 'SPELL' },
  {
    id: 'DISC',
    dbfId: 500,
    name: '发现源',
    cost: 2,
    type: 'SPELL',
    mechanics: ['DISCOVER'],
  },
];

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 60_000;
  tracker.detachGraceMs = 0;
  return tracker;
}

function header(): string[] {
  return [
    ...minimalGameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...rankedGameInfo(),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
}

/** 我方卡组：A1 / B2 / C3 各一张（英雄 Jaina） */
function myDeckCode(): string {
  return makeCode({ heroes: [7], x1: [101, 102, 103] });
}

test('sideboardRemaining：按打出数扣减，不混入主卡组离库数', () => {
  assert.equal(sideboardRemaining(1, 0), 1);
  assert.equal(sideboardRemaining(1, 1), 0, '打出即扣备牌');
  assert.equal(sideboardRemaining(1, 2), 0, '下限 0');
  assert.equal(sideboardRemaining(2, 1), 1);
  assert.equal(sideboardRemaining(1, -1), 1, 'played 负值按 0');
});

/* ------------------------------------------------------------------ T-05 */

test('T-05：replayDeckHistory 我方 / 对手共用一份口径（实体路径跳过生成牌，兜底含 milled+discarded）', () => {
  const seen: [string, number][] = [];
  const grave: GraveEntry[] = [
    { cardId: 'A1', count: 1, kind: 'milled' },
    { cardId: 'B2', count: 2, kind: 'discarded' },
    { cardId: 'C3', count: 3, kind: 'died' },
  ];
  // 实体路径：debited 非空 → 只按离库实体扣，生成牌跳过
  const mode = replayDeckHistory(
    {
      debited: new Set([1, 2, 3]),
      generated: new Set([2]),
      origins: new Map([
        [1, 'A1'],
        [2, 'B2'],
        [3, 'C3'],
      ]),
      played: new Map([['A1', 9]]),
      grave,
      handFromDeck: ['B2'],
    },
    (cardId, n) => seen.push([cardId, n]),
  );
  assert.equal(mode, 'entity');
  assert.deepEqual(seen, [
    ['A1', 1],
    ['C3', 1],
  ]);

  // 兜底路径：debited 为空 → 打出 + milled + discarded + 仍在手的卡组牌；died 不扣
  seen.length = 0;
  const fallback = replayDeckHistory(
    {
      debited: new Set(),
      generated: new Set(),
      origins: new Map(),
      played: new Map([['A1', 2]]),
      grave,
      handFromDeck: ['C3'],
    },
    (cardId, n) => seen.push([cardId, n]),
  );
  assert.equal(fallback, 'fallback');
  assert.deepEqual(seen, [
    ['A1', 2],
    ['A1', 1],
    ['B2', 2],
    ['C3', 1],
  ]);
});

test('T-05：我方对局中导入不再对生成牌离库多扣卡组条目', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  // 对手牌库的牌被换到我方牌库（生成牌），随后离库
  raw(tracker).onPower({
    type: 'controlChange',
    entityId: 70,
    cardId: 'A1',
    zone: 'DECK',
    fromController: 2,
    toController: 1,
  });
  raw(tracker).onPower({
    type: 'zone',
    entityId: 70,
    cardId: 'A1',
    controller: 1,
    from: 'DECK',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(tracker.importDeck(myDeckCode()), null);
  const deck = tracker.deckVM();
  const a1 = deck?.cards.find((c) => c.cardId === 'A1');
  assert.equal(a1?.remaining, 1, '生成牌离库不得扣卡组条目');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-07 */

test('T-07：英雄 dbf 在绑定卡组时解码一次，deckVM 不再每帧解码', () => {
  const tracker = makeTracker();
  assert.equal(tracker.activeHeroDbf, undefined);
  assert.equal(tracker.importDeck(myDeckCode()), null);
  // 还没调过 deckVM 就已经有值 → 解码发生在 applyActiveDeck 而不是视图函数里
  assert.equal(tracker.activeHeroDbf, 7);
  assert.equal(tracker.deckVM()?.heroDbf, 7);
  // 解绑后同步清空
  tracker.clearManualDeck();
  assert.equal(tracker.activeHeroDbf, undefined);
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-18 */

test('T-18：Decks.log 里的坏卡组码解码失败会 warn 且不留半个绑定', () => {
  const tracker = makeTracker();
  const warns: string[] = [];
  const orig = console.warn;
  console.warn = (...args: unknown[]) => {
    warns.push(args.map(String).join(' '));
  };
  try {
    tracker.feedDecks([
      'D 10:00:00.0000000 Finding Game With Deck:',
      'D 10:00:00.0000000 ### 坏卡组',
      'D 10:00:00.0000000 # Deck ID: 1',
      // 合法 base64、长度够，但内容不是合法卡组码
      'D 10:00:00.0000000 /////////////////////8=',
    ]);
  } finally {
    console.warn = orig;
  }
  assert.equal(tracker.activeCode, null, '坏码不得留下绑定');
  assert.equal(tracker.activeHeroDbf, undefined);
  assert.ok(
    warns.some((w) => w.includes('decode deckstring failed')),
    `应有解码失败告警，实际：${JSON.stringify(warns)}`,
  );
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-12 */

test('T-12：结算停留期内排队的新卡组是下一局的，不得按上一局历史扣减', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  assert.equal(tracker.importDeck(myDeckCode()), null);
  // 本局打掉一张 A1
  raw(tracker).onPower({
    type: 'zone',
    entityId: 41,
    cardId: 'A1',
    controller: 1,
    from: 'DECK',
    to: 'PLAY',
    duringMulligan: false,
    beingPlayed: true,
    setupPhase: false,
    premium: 0,
  });
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 3,
    localResolved: true,
    logTime: '10:05:00.0000000',
  });
  assert.equal(cs(tracker).game.inGame, false);
  // 结算停留期内排队下一局的卡组（seq 比本局消费掉的新）
  tracker.feedDecks([
    'D 10:06:00.0000000 Finding Game With Deck:',
    'D 10:06:00.0000000 ### 下一副',
    'D 10:06:00.0000000 # Deck ID: 77',
    `D 10:06:00.0000000 ${myDeckCode()}`,
  ]);
  const a1 = tracker.deckVM()?.cards.find((c) => c.cardId === 'A1');
  assert.equal(a1?.remaining, 1, '新卡组必须满编，不得按上一局历史扣');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-14 */

test('T-14：迟到的 EntitiesChosen 按 choiceId 归因，不关掉后开的发现面板', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  const before = cs(tracker).myDiscovers;
  // #1 发现（来源带 DISCOVER 机制）
  raw(tracker).onPower({
    type: 'discover',
    choiceId: 1,
    playerId: 1,
    sourceCardId: 'DISC',
    cards: [{ cardId: 'A1' }],
  });
  // #2 发现（来源不带 DISCOVER）先结束 → 面板换成 #2
  raw(tracker).onPower({
    type: 'discover',
    choiceId: 2,
    playerId: 1,
    sourceCardId: 'C3',
    cards: [{ cardId: 'B2' }],
  });
  assert.equal(cs(tracker).discover?.choiceId, 2);
  // 迟到的 EntitiesChosen(#1)：只结算 #1 的计数，#2 面板必须还在
  raw(tracker).onPower({ type: 'discoverEnd', choiceId: 1 });
  assert.equal(cs(tracker).myDiscovers, before + 1, '#1 的来源卡带 DISCOVER，应计数');
  assert.equal(cs(tracker).discover?.choiceId, 2, '迟到的 #1 不得关掉 #2 面板');
  // #2 自己结束：来源无 DISCOVER 机制，不计数
  raw(tracker).onPower({ type: 'discoverEnd', choiceId: 2 });
  assert.equal(cs(tracker).myDiscovers, before + 1);
  assert.equal(cs(tracker).discover, null);
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-15 */

test('T-15：我方无身份奥秘进 SECRET 区不得混进对手 activeSecrets', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  raw(tracker).onPower({
    type: 'zone',
    entityId: 55,
    cardId: '',
    controller: 1,
    from: 'HAND',
    to: 'SECRET',
    duringMulligan: false,
    beingPlayed: true,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(tracker.debugCollectionSizes().activeSecrets, 0, '我方奥秘不进对手池');
  // 对手同形状事件仍照常进池
  raw(tracker).onPower({
    type: 'zone',
    entityId: 56,
    cardId: '',
    controller: 2,
    from: 'HAND',
    to: 'SECRET',
    duringMulligan: false,
    beingPlayed: true,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(tracker.debugCollectionSizes().activeSecrets, 1);
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-16 */

test('T-16：对手牌库的牌换到我方牌库后抽出，不得扣我方同名卡组条目', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  assert.equal(tracker.importDeck(myDeckCode()), null);
  raw(tracker).onPower({
    type: 'controlChange',
    entityId: 80,
    cardId: 'B2',
    zone: 'DECK',
    fromController: 2,
    toController: 1,
  });
  assert.equal(cs(tracker).myDeckGenerated.has(80), true, '须登记为我方牌库里的生成牌');
  assert.equal(cs(tracker).myDeckOrigin.get(80), 'B2');
  raw(tracker).onPower({
    type: 'zone',
    entityId: 80,
    cardId: 'B2',
    controller: 1,
    from: 'DECK',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  const b2 = tracker.deckVM()?.cards.find((c) => c.cardId === 'B2');
  assert.equal(b2?.remaining, 1, '抽出的是换来的那张，卡组条目不动');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-17 */

test('T-17：身份未知离库后经 HAND 回到同一牌库，不得记成「获得」的生成牌', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  assert.equal(tracker.importDeck(myDeckCode()), null);
  const zone = (o: Record<string, unknown>) =>
    raw(tracker).onPower({
      type: 'zone',
      duringMulligan: false,
      beingPlayed: false,
      setupPhase: false,
      premium: 0,
      ...o,
    });
  // 身份未知离库（隐藏挂账）
  zone({ entityId: 90, cardId: '', controller: 1, from: 'DECK', to: 'HAND' });
  assert.equal(cs(tracker).pendingDeckExit.get(90)?.mine, true);
  // 经 HAND 回到同一副牌库（洗回手牌类效果），带上身份
  zone({ entityId: 90, cardId: 'C3', controller: 1, from: 'HAND', to: 'DECK' });
  assert.equal(cs(tracker).myDeckGenerated.has(90), false, '回到同一牌库不是生成牌');
  assert.equal(cs(tracker).myDeckDebited.has(90), false, '挂账已销账');
  assert.equal(cs(tracker).myDeckOrigin.get(90), 'C3');
  const c3 = tracker.deckVM()?.cards.find((c) => c.cardId === 'C3');
  assert.equal(c3?.remaining, 1, '净变化为零');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-19 */

test('T-19：gameVM / deckVM 不再写 openingCoinPlay，先后手由入手事件路径判定', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  raw(tracker).onPower({ type: 'turn', turn: 1, currentPlayerId: 1 });
  // 手动往手牌塞 3 张已知牌：视图函数不得据此判定先手
  const session = cs(tracker);
  session.myHand.set(1, 'A1');
  session.myHand.set(2, 'B2');
  session.myHand.set(3, 'C3');
  assert.equal(tracker.gameVM().coinPlay, undefined, 'gameVM 是纯读视图');
  tracker.deckVM();
  assert.equal(session.openingCoinPlay, undefined, 'deckVM 也不得写状态');
  // 真正的入手事件才触发判定
  raw(tracker).onPower({
    type: 'zone',
    entityId: 4,
    cardId: 'REV_COIN2',
    controller: 1,
    from: 'DECK',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(session.openingCoinPlay, 'coin');
  assert.equal(tracker.gameVM().coinPlay, 'coin');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-20 */

test('T-20：turnStartedAt 只由 gameVM 从 turnStartWall 派生，事件路径不再死写', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  raw(tracker).onPower({ type: 'turn', turn: 1, currentPlayerId: 1 });
  const session = cs(tracker);
  assert.equal(
    Object.prototype.hasOwnProperty.call(session.game, 'turnStartedAt') &&
      session.game.turnStartedAt !== undefined,
    false,
    '事件路径不再往 cs.game 写 turnStartedAt',
  );
  assert.ok(session.turnStartWall > 0);
  assert.equal(tracker.gameVM().turnStartedAt, session.turnStartWall);
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 1,
    localResolved: true,
    logTime: '10:05:00.0000000',
  });
  assert.equal(tracker.gameVM().turnStartedAt, undefined, '局已结束不再报回合起点');
  tracker.dispose();
});

/* --------------------------------------------------------- T-22 / L-29 */

test('T-22 / L-29：resetSession 不做同步 statSync；日期锚在每批 catchup 行到达时刷新', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-logsession-'));
  try {
    const logFile = path.join(dir, 'Power.log');
    fs.writeFileSync(logFile, '');
    const tracker = makeTracker();
    tracker.resetSession(dir);
    assert.equal(tracker.logSessionAnchorTs, 0, 'resetSession 不得在主线程 stat 日志文件');
    // 实时行不取锚
    tracker.feedPower([], false);
    assert.equal(tracker.logSessionAnchorTs, 0);
    // catchup 批次到达时才 stat：拖到跨日后才成功的追赶拿到的是当时的 mtime
    const future = Date.now() + 26 * 60 * 60 * 1000;
    fs.utimesSync(logFile, new Date(future), new Date(future));
    tracker.feedPower([], true);
    assert.equal(Math.round(tracker.logSessionAnchorTs), Math.round(future));
    // 会话解绑后回落
    tracker.resetSession('');
    tracker.feedPower([], true);
    assert.equal(tracker.logSessionAnchorTs, 0);
    tracker.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

/* ------------------------------------------------------------------ T-24 */

test('T-24：洗入牌库按目标牌库控制者归边（对手往我牌库塞的炸弹计我方）', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  raw(tracker).onPower({ type: 'turn', turn: 3, currentPlayerId: 2 });
  const before = cs(tracker).myShuffled;
  raw(tracker).onPower({
    type: 'zone',
    entityId: 95,
    cardId: 'C3',
    controller: 1, // 目标牌库是我的
    fromController: 2, // 洗的人是对手
    from: 'PLAY',
    to: 'DECK',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).myShuffled, before + 1, '按目标牌库控制者计入我方');
  assert.equal(cs(tracker).oppShuffled, 0);
  tracker.dispose();
});

/* ------------------------------------------------------------------ L-21 */

test('L-21：战棋战绩不写 oppName（大厅最后一名玩家不是对手）', () => {
  const tracker = makeTracker();
  const records: MatchRecord[] = [];
  tracker.onMatch = (m) => {
    records.push(m);
  };
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_BATTLEGROUNDS' });
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 12,
    localResolved: true,
    myName: 'Me#123',
    oppName: 'Someone#9999',
    logTime: '10:20:00.0000000',
  });
  assert.equal(records.length, 1);
  assert.equal(records[0]?.oppName, undefined, '战棋不得写 oppName');
  assert.equal(cs(tracker).oppName, undefined, '会话里也不得留下大厅玩家名');
  tracker.dispose();
});

test('L-21：构筑战绩照常写 oppName', () => {
  const tracker = makeTracker();
  const records: MatchRecord[] = [];
  tracker.onMatch = (m) => {
    records.push(m);
  };
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_RANKED' });
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 8,
    localResolved: true,
    myName: 'Me#123',
    oppName: 'Rival#1',
    logTime: '10:10:00.0000000',
  });
  assert.equal(records[0]?.oppName, 'Rival#1');
  tracker.dispose();
});

/* ------------------------------------------------------------------ L-23 */

test('L-23：localPlayer 永不解析时弱启发按「只有我方手牌带身份」认边，缓冲按序重放', () => {
  const tracker = makeTracker();
  const warns: string[] = [];
  const orig = console.warn;
  console.warn = (...args: unknown[]) => {
    warns.push(args.map(String).join(' '));
  };
  try {
    // 没有 localPlayer 事件：turn 与 zone 全部进缓冲
    raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
    raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_RANKED' });
    for (const entityId of [61, 62]) {
      raw(tracker).onPower({
        type: 'zone',
        entityId,
        cardId: 'A1',
        controller: 1,
        from: 'DECK',
        to: 'HAND',
        duringMulligan: false,
        beingPlayed: false,
        setupPhase: false,
        premium: 0,
      });
    }
    assert.equal(cs(tracker).myPlayerId, 0);
    assert.equal(tracker.gameVM().localUnresolved, true, '未解析必须透出，面板为空不是没牌');
    // 回合推进是弱启发的检查点
    raw(tracker).onPower({ type: 'turn', turn: 3, currentPlayerId: 1 });
  } finally {
    console.warn = orig;
  }
  assert.equal(cs(tracker).myPlayerId, 1, '弱启发认定我方为 1');
  assert.equal(cs(tracker).localHeuristic, true);
  assert.equal(cs(tracker).myHand.size, 2, '缓冲已按序重放');
  assert.equal(cs(tracker).game.turn, 3);
  assert.equal(tracker.gameVM().localUnresolved, undefined);
  assert.ok(warns.some((w) => w.includes('heuristic')));
  tracker.dispose();
});

test('L-23：双方都有带身份手牌时不猜；解析器结论与弱启发冲突时透出不可信', () => {
  const tracker = makeTracker();
  const orig = console.warn;
  console.warn = () => {};
  try {
    raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
    const hand = (entityId: number, controller: number) =>
      raw(tracker).onPower({
        type: 'zone',
        entityId,
        cardId: 'A1',
        controller,
        from: 'DECK',
        to: 'HAND',
        duringMulligan: false,
        beingPlayed: false,
        setupPhase: false,
        premium: 0,
      });
    hand(61, 1);
    hand(62, 2);
    raw(tracker).onPower({ type: 'turn', turn: 2, currentPlayerId: 1 });
    assert.equal(cs(tracker).myPlayerId, 0, '两侧都有身份 → 不猜');

    // 只剩一侧 → 猜中 1；随后解析器说是 2 → 冲突透出
    hand(63, 1);
    hand(64, 1);
    const tracker2 = makeTracker();
    raw(tracker2).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
    for (const entityId of [71, 72]) {
      raw(tracker2).onPower({
        type: 'zone',
        entityId,
        cardId: 'A1',
        controller: 1,
        from: 'DECK',
        to: 'HAND',
        duringMulligan: false,
        beingPlayed: false,
        setupPhase: false,
        premium: 0,
      });
    }
    raw(tracker2).onPower({ type: 'turn', turn: 2, currentPlayerId: 1 });
    assert.equal(cs(tracker2).myPlayerId, 1);
    raw(tracker2).onPower({ type: 'localPlayer', playerId: 2, name: 'Me#123' });
    assert.equal(cs(tracker2).localHeuristicConflict, true);
    assert.equal(tracker2.gameVM().localUnresolved, true, '冲突局必须透出不可信');
    tracker2.dispose();
  } finally {
    console.warn = orig;
  }
  tracker.dispose();
});

test('duringMulligan：缓冲回放不得把已关闭的换牌窗重新打开', () => {
  const tracker = makeTracker();
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  raw(tracker).onPower({ type: 'mulligan', active: true });
  assert.equal(tracker.gameVM().duringMulligan, true);
  raw(tracker).onPower({
    type: 'zone',
    entityId: 61,
    cardId: 'A1',
    controller: 1,
    from: 'DECK',
    to: 'HAND',
    duringMulligan: true,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).myPlayerId, 0, 'zone 进缓冲');
  raw(tracker).onPower({ type: 'mulligan', active: false });
  assert.equal(tracker.gameVM().duringMulligan, false);
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  assert.equal(
    tracker.gameVM().duringMulligan,
    false,
    '回放带 duringMulligan=true 的 zone 不得把换牌窗重新打开',
  );
  assert.equal(cs(tracker).myHand.size, 1);
  tracker.dispose();
});

/* ------------------------------------------------------------------ L-28 */

test('L-28：乱斗崩溃重连的合成局不得再被 dropStaleBrawlDeck 解绑', () => {
  const tracker = makeTracker();
  const brawl = () => {
    tracker.feedDecks([
      'D 10:00:00.0000000 Finding Game With Deck:',
      'D 10:00:00.0000000 ### 乱斗卡组',
      'D 10:00:00.0000000 # Deck ID: 5',
      `D 10:00:00.0000000 ${myDeckCode()}`,
    ]);
  };
  brawl();
  assert.equal(tracker.activeCode, myDeckCode());
  // 真实开局 + 结算：本局消费掉排队 seq
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_TAVERNBRAWL' });
  assert.equal(tracker.activeCode, myDeckCode(), '首次开局仍绑定（seq 更新）');
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 4,
    localResolved: true,
    logTime: '10:05:00.0000000',
  });

  // 炉石崩溃 → 会话重建（lastQueued 变 stale）→ 合成 gameStart 重连回同一局
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_10_00');
  brawl();
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:10:00.0000000' });
  raw(tracker).onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 4,
    localResolved: true,
    logTime: '10:12:00.0000000',
  });
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_15_00');
  raw(tracker).onPower({ type: 'gameStart', synthesized: true, logTime: '10:15:00.0000000' });
  assert.equal(tracker.debugSynthesizedBind(), true);
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_TAVERNBRAWL' });
  assert.equal(tracker.activeCode, myDeckCode(), 'allowStaleBind 放行的卡组不得被再次解绑');

  // 非重连的真实乱斗开局仍按 seq 解绑陈旧卡组
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_10_20_00');
  assert.equal(tracker.debugSynthesizedBind(), false);
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:20:00.0000000' });
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_TAVERNBRAWL' });
  assert.equal(tracker.activeCode, null, '无新排队事件的乱斗局仍解绑');
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-23 */

test('T-23：构筑热路径不再维护战棋会话字段（bg.* 只在战棋局 / GameType 未知时写）', () => {
  const tracker = makeTracker();
  const bg = () => tracker.debugSessions().bg;
  const handZone = (entityId: number) =>
    raw(tracker).onPower({
      type: 'zone',
      entityId,
      cardId: 'A1',
      controller: 1,
      from: 'DECK',
      to: 'HAND',
      duringMulligan: false,
      beingPlayed: false,
      setupPhase: false,
      cardType: 'MINION',
      premium: 1,
    });

  // GameType 尚未到达：异常可能先于 GameType，环境信息仍要收
  raw(tracker).onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  raw(tracker).onPower({ type: 'localPlayer', playerId: 1, name: 'Me#123' });
  handZone(200);
  assert.equal(bg().bgPremiumEntities.has(200), true, 'GameType 未知时仍维护');

  // 已知是构筑：热路径不再写 bg.*
  raw(tracker).onPower({ type: 'gameMeta', gameType: 'GT_RANKED', formatType: 'FT_STANDARD' });
  handZone(201);
  assert.equal(bg().bgPremiumEntities.has(201), false, '构筑热路径不得写 bgPremiumEntities');
  assert.equal(bg().bgHandTypes.size, 0);
  tracker.dispose();
});

/* ------------------------------------------------------------------ T-08 */

test('T-08：DeckIndex 是唯一写端——成员变化必清 cardId→dbf 缓存，读端不再 `!`', () => {
  const tracker = makeTracker();
  assert.equal(tracker.importDeck(myDeckCode()), null);
  assert.equal(tracker.dbfOf('A1'), 101);
  assert.equal(tracker.deck.debugLookupGet('A1'), 101);
  // 不在卡组的牌走负缓存，读端显式早退而不是 `entries.get(dbf)!`
  assert.equal(tracker.dbfOf('GAME_005'), null);
  assert.equal(tracker.deck.debugLookupGet('GAME_005'), null);
  // 换卡组（成员变化）→ 缓存必须清空
  assert.equal(tracker.importDeck(makeCode({ heroes: [7], x1: [102, 103] })), null);
  assert.equal(tracker.deck.debugLookupGet('A1'), undefined, '成员变化必须清缓存');
  assert.equal(tracker.deck.debugLookupSize(), 0);
  assert.equal(tracker.dbfOf('A1'), null, 'A1 已不在新卡组');
  assert.equal(tracker.deck.size, 2);
  tracker.dispose();
});
