import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { emptyConstructedSession, type ConstructedSession } from '../gameSession';
import {
  RECONNECT_HISTORY_DEEP_KEYS,
  RECONNECT_HISTORY_KEYS,
  RECONNECT_HISTORY_MAP_KEYS,
  RECONNECT_HISTORY_SCALAR_KEYS,
  RECONNECT_HISTORY_SET_KEYS,
  captureReconnectHistory,
  reconnectSnapshotUsable,
  restoreReconnectHistory,
} from '../trackerReconnect';
import { fullEntity, G, gameHeader, P, rankedGameInfo } from './fixtures/powerLog';
import { makeCode } from './fixtures/deckstring';

type RawPower = { onPower: (ev: unknown) => void };
const raw = (t: Tracker) => t as unknown as RawPower;
const cs = (t: Tracker) => t.debugSessions().cs;
const LS = (prev: string, cur: string) =>
  `D 10:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=${prev} currMode=${cur}`;

const CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
  { id: 'B2', dbfId: 102, name: '乙卡', cost: 2, type: 'MINION', cardClass: 'MAGE' },
  { id: 'GIFT', dbfId: 900, name: '礼物', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
];

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.postGameClearMs = 60_000;
  return tracker;
}

function header(): string[] {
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

function synthGameStart(tracker: Tracker): void {
  raw(tracker).onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
}

/** 合成快照把整手牌重放成 CREATED→HAND */
function replayHand(tracker: Tracker, entityId: number, cardId: string): void {
  raw(tracker).onPower({
    type: 'zone',
    entityId,
    cardId,
    controller: 1,
    from: 'CREATED',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
    synthesizedSnapshot: true,
  });
}

function playFromHand(tracker: Tracker, entityId: number, cardId: string): void {
  raw(tracker).onPower({
    type: 'zone',
    entityId,
    cardId,
    controller: 1,
    from: 'HAND',
    to: 'PLAY',
    duringMulligan: false,
    beingPlayed: true,
    setupPhase: false,
    premium: 0,
  });
}

test('T-01：卡组码不匹配的重连（竞技场 / 换卡组）下，快照重放的手牌不得标 gained', () => {
  const tracker = makeTracker();
  // 没有任何卡组（竞技场 / 乱斗）：整手牌来自本人牌库，重连前从未被标 gained
  tracker.feedPower(header(), false);
  raw(tracker).onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'A1',
    controller: 1,
    from: 'DECK',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).myHandGained.has(20), true, '无卡组时抽牌按 foreign 标（原有口径）');
  cs(tracker).myHandGained.delete(20);
  // 一张真·获得牌（发现所得）
  raw(tracker).onPower({
    type: 'zone',
    entityId: 21,
    cardId: 'GIFT',
    controller: 1,
    from: 'SETASIDE',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).myHandGained.has(21), true);

  tracker.resetSession();
  synthGameStart(tracker);
  cs(tracker).myPlayerId = 1;
  cs(tracker).game.turn = 5;
  replayHand(tracker, 20, 'A1');
  replayHand(tracker, 21, 'GIFT');
  assert.equal(
    cs(tracker).myHandGained.has(20),
    false,
    '快照期 CREATED→HAND 身份未知，不标 gained',
  );
  assert.equal(cs(tracker).myHandGained.get(21)?.cardId, 'GIFT', '断线前的获得牌按快照恢复');

  playFromHand(tracker, 20, 'A1');
  playFromHand(tracker, 21, 'GIFT');
  assert.equal(cs(tracker).myNotInDeckPlayed, 1, '只有真获得牌计入非卡组牌打出');
});

test('T-01：合成快照结束后（真实块）入手的牌照常按来源判定', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  tracker.resetSession();
  synthGameStart(tracker);
  cs(tracker).myPlayerId = 1;
  raw(tracker).onPower({
    type: 'zone',
    entityId: 30,
    cardId: 'GIFT',
    controller: 1,
    from: 'CREATED',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).myHandGained.has(30), true, '非快照期的 CREATED→HAND 仍是获得');
});

test('T-03：离开对局场景（GAMEPLAY→HUB）后快照作废，随后的合成局不吸入', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...header(),
      P(
        'TAG_CHANGE Entity=[entityName=Jaina id=10 zone=PLAY zonePos=0 cardId=HERO_08 player=1] tag=DAMAGE value=3 ',
      ),
      ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=40 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.equal(cs(tracker).myMinionsDied, 1);
  tracker.feedLoading([LS('HUB', 'GAMEPLAY')]);
  tracker.resetSession('/tmp/hs/Logs/Hearthstone_2026_09_09_11_00_00');
  const internals = tracker as unknown as { reconnectHistoryState: unknown };
  assert.ok(internals.reconnectHistoryState, 'inGame 换会话留下快照');

  // 新会话的 LoadingScreen 先显示这局已经结束（回到主界面）
  tracker.feedLoading([LS('HUB', 'GAMEPLAY'), LS('GAMEPLAY', 'HUB')]);
  assert.equal(internals.reconnectHistoryState, null, '对局已结束 → 快照作废');
  synthGameStart(tracker);
  assert.equal(cs(tracker).myMinionsDied, 0, '作废的快照不得被后续合成局吞入');
});

test('T-03：快照超过 TTL 作废；有效期内正常消费', () => {
  const tracker = makeTracker();
  tracker.reconnectSnapshotTtlMs = 50;
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=40 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  tracker.resetSession();
  const originalNow = Date.now;
  try {
    const base = originalNow();
    Date.now = () => base + 10;
    synthGameStart(tracker);
    assert.equal(cs(tracker).myMinionsDied, 1, '有效期内消费');
  } finally {
    Date.now = originalNow;
  }

  const late = makeTracker();
  late.reconnectSnapshotTtlMs = 50;
  late.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=40 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  late.resetSession();
  try {
    const base = originalNow();
    Date.now = () => base + 10_000;
    synthGameStart(late);
    assert.equal(cs(late).myMinionsDied, 0, '过期快照不消费');
    const internals = late as unknown as { reconnectHistoryState: unknown };
    assert.equal(internals.reconnectHistoryState, null, '过期即作废，不留给下一局');
  } finally {
    Date.now = originalNow;
  }
  assert.equal(reconnectSnapshotUsable(null, 0), false);
  assert.equal(reconnectSnapshotUsable({ logSessionKey: 'a', wall: 100 }, 150, 100), true);
  assert.equal(reconnectSnapshotUsable({ logSessionKey: 'a', wall: 100 }, 250, 100), false);
});

test('T-03：结算后的清场（postGameClear）也作废快照', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  tracker.resetSession();
  const internals = tracker as unknown as { reconnectHistoryState: unknown };
  assert.ok(internals.reconnectHistoryState);
  // 新会话里跑了一整局真实对局并结束 → finishPowerCatchup 清场
  tracker.feedPower(
    [
      ...header(),
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    true,
  );
  assert.equal(internals.reconnectHistoryState, null);
});

test('T-13：oppSummoned / mulliganCount / openingCoinPlay / oppPremium / myHandCreator / stolenHand / oppHandBuffs / secretManualExcluded 随重连恢复', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  const s = cs(tracker);
  s.oppSummoned.set('B2', { count: 2, creatorCardId: 'GIFT' });
  s.mulliganCount = 2;
  s.openingCoinPlay = 'coin';
  s.oppPremium.set('B2', 1);
  s.myHandCreator.set(20, 'GIFT');
  s.stolenHand.add(31);
  s.oppHandBuffs.set(31, new Map([[77, 'GIFT']]));
  s.secretManualExcluded.add('EX1_130');
  tracker.resetSession();
  synthGameStart(tracker);
  const r = cs(tracker);
  assert.notEqual(r, s, '会话对象已换新');
  assert.deepEqual(r.oppSummoned.get('B2'), { count: 2, creatorCardId: 'GIFT' });
  assert.notEqual(r.oppSummoned.get('B2'), s.oppSummoned.get('B2'), '深拷贝，不共引用');
  assert.equal(r.mulliganCount, 2);
  assert.equal(r.openingCoinPlay, 'coin');
  assert.equal(r.oppPremium.get('B2'), 1);
  assert.equal(r.myHandCreator.get(20), 'GIFT');
  assert.equal(r.stolenHand.has(31), true);
  assert.equal(r.oppHandBuffs.get(31)?.get(77), 'GIFT');
  assert.notEqual(r.oppHandBuffs.get(31), s.oppHandBuffs.get(31));
  assert.equal(r.secretManualExcluded.has('EX1_130'), true);
  assert.equal(tracker.gameVM().coinPlay, 'coin');
  assert.equal(tracker.oppVM().mulliganCount, 2);
});

test('T-09：字段清单单源——捕获 / 恢复按清单循环，清单外的字段不动，清单内无遗漏', () => {
  const src = emptyConstructedSession();
  // 给每个清单字段一个非默认值
  for (const key of RECONNECT_HISTORY_SCALAR_KEYS) {
    const cur = src[key];
    if (typeof cur === 'number') (src as Record<typeof key, unknown>)[key] = 7;
    else if (typeof cur === 'boolean') (src as Record<typeof key, unknown>)[key] = true;
    else (src as Record<typeof key, unknown>)[key] = 'play';
  }
  for (const key of RECONNECT_HISTORY_MAP_KEYS) (src[key] as Map<unknown, unknown>).set(1, 1);
  for (const key of RECONNECT_HISTORY_SET_KEYS) (src[key] as Set<unknown>).add(1);
  src.myGrave.set('A1\0died', { cardId: 'A1', count: 1, kind: 'died', diedTurns: [3] });
  src.oppGrave.set('B2\0milled', { cardId: 'B2', count: 1, kind: 'milled' });
  src.oppEntries.set(102, { dbfId: 102, initial: 2, remaining: 1 });
  src.oppHand.set(31, { entityId: 31, turn: 2, origin: 'drawn', cardId: 'B2' });
  src.oppSummoned.set('B2', { count: 1 });
  src.oppHandBuffs.set(31, new Map([[5, 'GIFT']]));
  src.myHandGained.set(20, { cardId: 'GIFT', foreign: false });
  // 清单外的字段：不得被捕获 / 恢复
  src.myPlayerId = 3;
  src.myCardsPlayedThisTurn = 9;

  const snap = captureReconnectHistory(src);
  assert.deepEqual(Object.keys(snap).sort(), [...RECONNECT_HISTORY_KEYS].sort(), '快照键 = 清单');
  const dst = emptyConstructedSession();
  restoreReconnectHistory(dst, snap);
  for (const key of RECONNECT_HISTORY_SCALAR_KEYS) assert.equal(dst[key], src[key], key);
  for (const key of RECONNECT_HISTORY_MAP_KEYS) {
    assert.deepEqual(
      [...(dst[key] as Map<unknown, unknown>)],
      [...(src[key] as Map<unknown, unknown>)],
    );
    assert.notEqual(dst[key], src[key], `${key} 不得共引用`);
  }
  for (const key of RECONNECT_HISTORY_SET_KEYS) {
    assert.deepEqual([...(dst[key] as Set<unknown>)], [...(src[key] as Set<unknown>)]);
    assert.notEqual(dst[key], src[key]);
  }
  assert.deepEqual(dst.myGrave.get('A1\0died'), src.myGrave.get('A1\0died'));
  assert.notEqual(dst.myGrave.get('A1\0died')?.diedTurns, src.myGrave.get('A1\0died')?.diedTurns);
  assert.deepEqual(dst.oppEntries.get(102), src.oppEntries.get(102));
  assert.equal(dst.oppHand.size, 0, 'oppHand 不整表还原');
  assert.deepEqual(dst.reconnectOppHandReplay.get(31), src.oppHand.get(31));
  assert.equal(dst.myHandGained.size, 0, 'myHandGained 不整表还原');
  assert.deepEqual(dst.reconnectMyHandGainedReplay.get(20), src.myHandGained.get(20));
  assert.equal(dst.myPlayerId, 0, '清单外字段不动');
  assert.equal(dst.myCardsPlayedThisTurn, 0);
  // 清单分组互不重叠
  const all = [
    ...RECONNECT_HISTORY_SCALAR_KEYS,
    ...RECONNECT_HISTORY_MAP_KEYS,
    ...RECONNECT_HISTORY_SET_KEYS,
    ...RECONNECT_HISTORY_DEEP_KEYS,
  ] as readonly (keyof ConstructedSession)[];
  assert.equal(new Set(all).size, all.length);
});

test('T-09：重连恢复对手 oppEntries 后 dbf 缓存已清（旧负缓存不得毒化扣减）', () => {
  const tracker = makeTracker();
  tracker.feedPower(header(), false);
  // 导入前查一次 → 负缓存
  assert.equal(tracker.oppDbfOf('B2'), null);
  assert.equal(tracker.importOpponentDeck(makeCode({ heroes: [8], x1: [102, 101] })), null);
  assert.equal(tracker.oppDbfOf('B2'), 102);
  tracker.resetSession();
  synthGameStart(tracker);
  assert.equal(cs(tracker).oppDbfByCardId.size, 0, '恢复 oppEntries 必须清缓存');
  assert.equal(tracker.oppDbfOf('B2'), 102);
});
