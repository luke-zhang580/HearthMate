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

/** 一局紧凑日志：若干实体、对手手牌、墓地、对局结束 */
function oneGame(): string[] {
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
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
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
