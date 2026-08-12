import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { PowerLogParser, PowerEvent } from '../hs/powerLog';
import { normalizeSecretId, secretsEliminatedBy } from '../hs/secrets';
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

function fixtureLines(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=10'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=11'),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(22, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 我方调度抽牌：实体 20 揭示为 CS2_029 并进入手牌
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    // 对手暗抽：实体 30 进手牌（不揭示）
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    // 我打出 CS2_029
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1',
    ),
    P('TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY '),
    P('BLOCK_END'),
    // 对手打出：block 内先揭示再入场
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
    ),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_030',
    ),
    P('    tag=ZONE value=PLAY'),
    P('BLOCK_END'),
    // 对局结束
    P('TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('parser: local player, zones, plays, result', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of fixtureLines()) parser.handleLine(line);

  const local = events.find((e) => e.type === 'localPlayer');
  assert.ok(local && local.type === 'localPlayer');
  assert.equal(local.playerId, 1);
  assert.equal(local.name, 'Me#123');

  const heroes = events.filter((e) => e.type === 'hero');
  assert.deepEqual(
    heroes.map((h) => h.type === 'hero' && [h.playerId, h.heroCardId]),
    [
      [1, 'HERO_08'],
      [2, 'HERO_01'],
    ],
  );

  const myDraw = events.find((e) => e.type === 'zone' && e.entityId === 20 && e.from === 'DECK' && e.to === 'HAND');
  assert.ok(myDraw && myDraw.type === 'zone');
  assert.equal(myDraw.cardId, 'CS2_029');
  assert.equal(myDraw.controller, 1);
  assert.ok(myDraw.duringMulligan);

  const oppPlay = events.find((e) => e.type === 'zone' && e.entityId === 30 && e.from === 'HAND' && e.to === 'PLAY');
  assert.ok(oppPlay && oppPlay.type === 'zone');
  assert.equal(oppPlay.cardId, 'CS2_030');
  assert.ok(oppPlay.beingPlayed);

  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'WON');
  assert.equal(over.myName, 'Me#123');
  assert.equal(over.oppName, 'Rival#456');
});

test('tracker: aggregates opponent plays and match record', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(fixtureLines(), false);

  const opp = tracker.oppVM();
  assert.equal(opp.played.length, 1);
  assert.equal(opp.played[0].cardId, 'CS2_030');
  assert.equal(opp.played[0].count, 1);
  assert.equal(opp.name, 'Rival#456');

  const game = tracker.gameVM();
  assert.equal(game.inGame, false);
  assert.equal(game.result, 'WON');
  assert.equal(game.turn, 1);

  assert.equal(recorded.length, 1);
  const rec = recorded[0] as Record<string, unknown>;
  assert.equal(rec.result, 'WON');
  assert.equal(rec.gameType, 'GT_RANKED');
  assert.equal(rec.oppName, 'Rival#456');
});

test('parser: PLAYSTATE with numeric entity refs', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=CONCEDED '),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
  for (const l of lines) parser.handleLine(l);
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'LOST');
  // 数字引用不应污染玩家名
  assert.equal(over.oppName, undefined);
});

test('secrets: trigger table & id normalization', () => {
  assert.ok(secretsEliminatedBy('ATTACK_HERO').includes('EX1_289')); // 寒冰屏障
  assert.ok(secretsEliminatedBy('MINION_PLAYED').includes('EX1_294')); // 镜像实体
  assert.ok(secretsEliminatedBy('ATTACK_MINION').includes('EX1_554')); // 蛇形陷阱
  assert.equal(normalizeSecretId('CORE_EX1_611'), 'EX1_611');
});

test('parser attack event + tracker secret lifecycle', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const events: PowerEvent[] = [];
  const origHandler = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    origHandler(e);
  };

  // 开局部分（复用主 fixture 到 MAIN_READY）
  const header = fixtureLines().slice(0, fixtureLines().findIndex((l) => l.includes('BLOCK_START')) );
  tracker.feedPower(header, false);

  // 对手盖下一个隐藏奥秘
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()?.count, 1);

  // 我用随从攻击对方英雄 → 应发出 attack 事件
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_01 player=2] SubOption=-1',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const atk = events.find((e) => e.type === 'attack');
  assert.ok(atk && atk.type === 'attack');
  assert.equal(atk.attackerController, 1);
  assert.equal(atk.attackerIsHero, false);
  assert.equal(atk.targetController, 2);
  assert.equal(atk.targetIsHero, true);
  assert.equal(tracker.secretVM()?.count, 1);

  // 手动排除/恢复不崩溃
  tracker.toggleSecret('EX1_289');
  tracker.toggleSecret('EX1_289');

  // 奥秘被揭示 → 从跟踪移除
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] CardID=EX1_289',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    ],
    false,
  );
  assert.equal(tracker.secretVM(), null);
});

test('tracker: catchup does not record matches', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);
  tracker.feedPower(fixtureLines(), true);
  assert.equal(recorded.length, 0);
  // 追赶回放到"对局已结束"状态：残留立即清空（应用重启在结算画面时给干净界面）
  assert.equal(tracker.gameVM().result, undefined);
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.oppVM().played.length, 0);
});
