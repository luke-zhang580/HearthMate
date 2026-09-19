import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { bgGameHeader, fullEntity, G, gameHeader, minimalGameHeader, P } from './fixtures/powerLog';

/** 一局紧凑日志：若干实体、对手手牌、墓地、对局结束 */
function oneGame(): string[] {
  return [
    ...gameHeader({ heroEntity: false }),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P(
      'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD ',
    ),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('连续多局后内部集合尺寸回落，不跨局累积', (t) => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([{ id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' }]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  tracker.postGameClearMs = 60_000; // 避免测试期间异步清空干扰快照

  const snapshots: ReturnType<Tracker['debugCollectionSizes']>[] = [];
  for (let i = 0; i < 8; i++) {
    tracker.feedPower(oneGame(), false);
    snapshots.push(tracker.debugCollectionSizes());
  }

  const first = snapshots[0];
  assert.ok(first.entities > 0);
  assert.ok(first.oppHand > 0);
  for (let i = 1; i < snapshots.length; i++) {
    const s = snapshots[i];
    assert.equal(s.entities, first.entities, `entities grew at game ${i + 1}`);
    assert.equal(s.players, first.players);
    assert.equal(s.playStack, first.playStack);
    assert.equal(s.oppHand, first.oppHand, `oppHand grew at game ${i + 1}`);
    assert.equal(s.pending, first.pending);
    assert.equal(s.pendingDeckExit, first.pendingDeckExit);
    assert.equal(s.myGrave, first.myGrave);
    assert.equal(s.oppGrave, first.oppGrave);
    assert.equal(s.effects, first.effects);
    assert.equal(s.created, first.created);
    assert.equal(s.entityPos, first.entityPos);
    assert.equal(s.heroesBg, 0);
    assert.equal(s.bgMinionCombat, 0);
  }
});

test('resetSession 清空 tracker 集合与 powerLog 实体表', (t) => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([{ id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' }]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  tracker.postGameClearMs = 60_000;
  tracker.feedPower(oneGame(), false);

  const mid = tracker.debugCollectionSizes();
  assert.ok(mid.entities > 0);
  assert.ok(mid.oppHand > 0);

  tracker.resetSession();
  const z = tracker.debugCollectionSizes();
  assert.equal(z.entities, 0);
  assert.equal(z.players, 0);
  assert.equal(z.playStack, 0);
  assert.equal(z.pending, 0);
  assert.equal(z.pendingDeckExit, 0);
  assert.equal(z.oppHand, 0);
  assert.equal(z.entityPos, 0);
  assert.equal(z.created, 0);
  assert.equal(z.myGrave, 0);
  assert.equal(z.oppGrave, 0);
  assert.equal(z.effects, 0);
  assert.equal(z.questTagCache, 0);
  assert.equal(z.activeSecrets, 0);
  assert.equal(z.myHandGained, 0);
  assert.equal(z.heroesBg, 0);
  assert.equal(z.bgMinionCombat, 0);
  assert.equal(z.bgMyPlayMinions, 0);
  assert.equal(z.oppSummoned, 0);
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.oppVM().hand.length, 0);
});

test('detachSession 清空进行中对局 VM，语义同 resetSession', (t) => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([{ id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' }]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  // 宽限 0 = 立即解绑（L-22 宽限行为另有用例）
  tracker.detachGraceMs = 0;
  tracker.feedPower(
    [
      ...minimalGameHeader(),
      ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().inGame, true);
  tracker.detachSession();
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.debugCollectionSizes().entities, 0);
  assert.equal(tracker.debugCollectionSizes().activeSecrets, 0);
});

function inGameLines(): string[] {
  return [
    ...minimalGameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
}

test('L-22：detachSession 有宽限，宽限内 resetSession 回绑不丢对局；到期才清场', async (t) => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  tracker.detachGraceMs = 30;
  tracker.feedPower(inGameLines(), false);
  assert.equal(tracker.gameVM().inGame, true);

  // 日志根瞬时不可读 → detach 进入宽限，状态仍在
  tracker.detachSession();
  assert.equal(tracker.debugDetachPending(), true);
  assert.equal(tracker.gameVM().inGame, true, '宽限内不得清场');
  // 重复 detach 幂等
  tracker.detachSession();
  assert.equal(tracker.debugDetachPending(), true);

  // 目录恢复：watcher 重新发 session → resetSession 取消挂起的解绑（随后由 catchup 重建对局）
  tracker.resetSession('/tmp/hs-session-a');
  assert.equal(tracker.debugDetachPending(), false);
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(tracker.debugDetachPending(), false);

  // 再次 detach 且无人回绑：到期清场
  tracker.feedPower(inGameLines(), false);
  assert.equal(tracker.gameVM().inGame, true);
  tracker.detachSession();
  assert.equal(tracker.gameVM().inGame, true);
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.equal(tracker.debugDetachPending(), false);
  assert.equal(tracker.gameVM().inGame, false, '宽限到期必须清场');
  assert.equal(tracker.debugCollectionSizes().entities, 0);
});

test('T-21：debugCollectionSizes 暴露 playHp / playAtk / myDeckOrigin / pendingMatchWrites / playTimeline 并跨局回落', (t) => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([{ id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' }]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  tracker.postGameClearMs = 60_000;
  const sizes: ReturnType<Tracker['debugCollectionSizes']>[] = [];
  for (let i = 0; i < 4; i++) {
    tracker.feedPower(oneGame(), false);
    sizes.push(tracker.debugCollectionSizes());
  }
  for (const s of sizes) {
    assert.equal(typeof s.playHp, 'number');
    assert.equal(typeof s.playAtk, 'number');
    assert.equal(typeof s.myDeckOrigin, 'number');
    assert.equal(typeof s.playTimeline, 'number');
    assert.equal(typeof s.stolenHand, 'number');
    assert.equal(typeof s.myHandCreator, 'number');
    assert.equal(s.pendingMatchWrites, 0);
  }
  for (let i = 1; i < sizes.length; i++) {
    assert.equal(sizes[i].playHp, sizes[0].playHp);
    assert.equal(sizes[i].playAtk, sizes[0].playAtk);
    assert.equal(sizes[i].myDeckOrigin, sizes[0].myDeckOrigin);
    assert.equal(sizes[i].playTimeline, sizes[0].playTimeline);
    assert.equal(sizes[i].stolenHand, 0);
  }
});

test('T-23：随从池计数挂战棋会话——构筑局不写、跨局不累积', (t) => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' },
    { id: 'BG_MY_A', dbfId: 2002, name: '我方随从', cost: 1, type: 'MINION', techLevel: 1 },
    { id: 'TB_BaconShop_HERO_01', dbfId: 2003, name: '我方英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShop_HERO_02', dbfId: 2004, name: '对手英雄', cost: 0, type: 'HERO' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  t.after(() => tracker.dispose());
  tracker.postGameClearMs = 60_000;

  // 构筑局：热路径不再往任何会话写池计数
  tracker.feedPower(oneGame(), false);
  assert.equal('bgPoolSeen' in tracker.cs, false, '构筑会话不再背随从池集合');
  assert.equal(tracker.bg.bgPoolSeen.size, 0);
  assert.equal(tracker.bg.bgPoolCounted.size, 0);

  const bgGame = () => [
    ...bgGameHeader(),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    // B1：池计数只记我方占用，故这里用我方随从（controller=1）驱动
    ...fullEntity(60, 'BG_MY_A', 'PLAY', 1, 'MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];

  tracker.feedPower(bgGame(), false);
  const afterFirst = new Map(tracker.bg.bgPoolSeen);
  assert.deepEqual([...afterFirst.entries()], [['BG_MY_A', 1]], '战棋局写入战棋会话');

  tracker.feedPower(bgGame(), false);
  assert.deepEqual(
    [...tracker.bg.bgPoolSeen.entries()],
    [['BG_MY_A', 1]],
    '新一局 resetBg 换新集合，计数不跨局累积',
  );
  assert.equal(tracker.bg.bgPoolCounted.size, 1);
});
