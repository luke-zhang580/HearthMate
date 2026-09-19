/**
 * 会话状态结构化（审阅 §1.3-3）：场面战斗状态按实体聚合、三套重连快照合一。
 * 这里只验行为——结构重构不得改变任何对外语义。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { BOARD_TAG_FLAGS, boardEntityState, type BoardEntityState } from '../gameSession';
import {
  RECONNECT_DECK_KEYS,
  RECONNECT_HISTORY_KEYS,
  RECONNECT_ORACLE_KEYS,
  captureReconnectSnapshot,
  restoreReconnectSnapshot,
} from '../trackerReconnect';
import { emptyConstructedSession } from '../gameSession';
import { fullEntity, gameHeader, P, rankedGameInfo } from './fixtures/powerLog';

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
];

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 60_000;
  return tracker;
}

function opening(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...rankedGameInfo(),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

const REF = (id: number) => `[entityName=甲卡 id=${id} zone=PLAY zonePos=1 cardId=A1 player=1]`;

test('§1.3-3：场面关键词按实体聚合，标签落账与 BoardVM 语义不变', () => {
  const tracker = makeTracker();
  tracker.feedPower([...opening(), ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION')], false);
  tracker.feedPower(
    [
      P(`TAG_CHANGE Entity=${REF(40)} tag=ATK value=3 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=HEALTH value=4 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=DAMAGE value=1 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=TAUNT value=1 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=VENOMOUS value=1 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=MEGA_WINDFURY value=1 `),
      P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=1'),
    ],
    false,
  );
  const board = tracker.boardVM();
  assert.ok(board);
  const card = board!.mine.find((c) => c.entityId === 40);
  assert.ok(card, '随从必须在场面 VM 里');
  assert.equal(card!.atk, 3);
  assert.equal(card!.health, 3, 'BoardVM 的 health 是 HEALTH−DAMAGE');
  assert.equal(card!.taunt, true);
  assert.equal(card!.poisonous, true, 'VENOMOUS 与 POISONOUS 映到同一关键词');
  assert.equal(card!.windfury, true, 'MEGA_WINDFURY 同理');
  // 关掉一个关键词
  tracker.feedPower(
    [
      P(`TAG_CHANGE Entity=${REF(40)} tag=TAUNT value=0 `),
      P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=2'),
    ],
    false,
  );
  assert.equal(
    tracker.boardVM()?.mine.find((c) => c.entityId === 40)?.taunt,
    undefined,
    '标签归零即从关键词集合里去掉',
  );
});

test('§1.3-3：随从离场时整条场面状态一次销号（不再逐个集合 delete）', () => {
  const tracker = makeTracker();
  tracker.feedPower([...opening(), ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION')], false);
  tracker.feedPower(
    [
      P(`TAG_CHANGE Entity=${REF(40)} tag=ATK value=3 `),
      P(`TAG_CHANGE Entity=${REF(40)} tag=TAUNT value=1 `),
      P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=1'),
    ],
    false,
  );
  assert.equal(tracker.debugSessions().cs.board.size, 1);
  tracker.feedPower(
    [
      P(`TAG_CHANGE Entity=${REF(40)} tag=ZONE value=GRAVEYARD `),
      P('TAG_CHANGE Entity=GameEntity tag=NUM_TURNS_LEFT value=2'),
    ],
    false,
  );
  assert.equal(tracker.debugSessions().cs.board.size, 0, '离场后不留任何场面残留');
  assert.equal(tracker.boardVM(), null);
});

test('§1.3-3：BOARD_TAG_FLAGS 覆盖全部布尔关键词，boardEntityState 幂等建项', () => {
  const flags = new Set(Object.values(BOARD_TAG_FLAGS));
  assert.equal(flags.size, 12, '十二个布尔关键词');
  assert.equal(BOARD_TAG_FLAGS.POISONOUS, BOARD_TAG_FLAGS.VENOMOUS);
  assert.equal(BOARD_TAG_FLAGS.WINDFURY, BOARD_TAG_FLAGS.MEGA_WINDFURY);
  const board = new Map<number, BoardEntityState>();
  const first = boardEntityState(board, 7);
  first.flags.add('taunt');
  assert.equal(boardEntityState(board, 7), first, '同实体只建一次项');
  assert.equal(board.size, 1);
});

/* ---------------- 重连快照合一 ---------------- */

test('§1.3-3：三张白名单互不重叠，合起来就是快照拷贝的字段集', () => {
  const all = [...RECONNECT_HISTORY_KEYS, ...RECONNECT_ORACLE_KEYS, ...RECONNECT_DECK_KEYS];
  assert.equal(new Set(all).size, all.length, '同一字段不得落在两组里（恢复策略会打架）');
});

test('§1.3-3：一份快照按三种策略恢复——oracle/history 无条件，卡组组认卡组码', () => {
  const source = emptyConstructedSession();
  source.game.inGame = true;
  source.oppDeckModelTainted = true;
  source.myMinionsDied = 3; // history
  source.myPlayed.set('A1', 2); // oracle
  source.created.set('A1', 1); // deck
  source.counts.myDeck = 17;
  source.heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['S1'] });
  source.myHand.set(20, 'TSC_087');

  const snapshot = captureReconnectSnapshot(source, {
    logSessionKey: '/logs/Hearthstone_2026_09_19_10_00_00',
    wall: 1_000,
    activeCode: 'CODE_A',
    deckRemaining: new Map([[101, 1]]),
  });
  // 深拷贝：改源会话不得影响快照
  source.myPlayed.set('A1', 9);
  source.created.set('A1', 9);
  source.myMinionsDied = 9;

  const sameDeck = emptyConstructedSession();
  let applied: { entries: ReadonlyMap<number, number>; count: number } | null = null;
  restoreReconnectSnapshot(sameDeck, snapshot, {
    activeCode: 'CODE_A',
    applyDeckRemaining: (entries, count) => {
      applied = { entries, count };
    },
  });
  assert.equal(sameDeck.myMinionsDied, 3, 'history 无条件恢复且是拷贝');
  assert.equal(sameDeck.myPlayed.get('A1'), 2, 'oracle 无条件恢复且是拷贝');
  assert.equal(sameDeck.created.get('A1'), 1, '卡组码一致 → 卡组组恢复');
  assert.equal(sameDeck.oppDeckModelTainted, true, '污染位随快照继承');
  assert.deepEqual([...sameDeck.reconnectHeldReplay], [20], '断线时在手的 held 实体带走');
  assert.deepEqual(applied, { entries: new Map([[101, 1]]), count: 17 });

  const otherDeck = emptyConstructedSession();
  let otherApplied = false;
  restoreReconnectSnapshot(otherDeck, snapshot, {
    activeCode: 'CODE_B',
    applyDeckRemaining: () => {
      otherApplied = true;
    },
  });
  assert.equal(otherApplied, false, '换了卡组码就不回填逐卡剩余');
  assert.equal(otherDeck.created.size, 0, '卡组组不恢复');
  assert.equal(otherDeck.myMinionsDied, 3, 'history 仍无条件恢复');
  assert.equal(otherDeck.myPlayed.get('A1'), 2, 'oracle 仍无条件恢复');
});

test('§1.3-3：无 activeCode（竞技场 / 乱斗）时快照不伪造卡组组', () => {
  const source = emptyConstructedSession();
  source.game.inGame = true;
  const snapshot = captureReconnectSnapshot(source, {
    logSessionKey: '',
    wall: 1,
    activeCode: null,
    deckRemaining: new Map(),
  });
  assert.equal(snapshot.deck, null);
  const target = emptyConstructedSession();
  let applied = false;
  restoreReconnectSnapshot(target, snapshot, {
    activeCode: 'ANY',
    applyDeckRemaining: () => {
      applied = true;
    },
  });
  assert.equal(applied, false);
});
