import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { decodeDeckstring } from '../deckstring';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

function cs(t: Tracker) {
  return t.debugSessions().cs;
}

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

function fixtureHeader(): string[] {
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
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    ...fullEntity(41, 'CS2_121', 'PLAY', 2, 'MINION'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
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
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
  ];
}

function writeVarint(n: number, out: number[]): void {
  let v = n >>> 0;
  while (v >= 0x80) {
    out.push((v & 0x7f) | 0x80);
    v >>>= 7;
  }
  out.push(v);
}

function encodeTinyDeck(heroDbf: number, singles: number[], doubles: number[] = []): string {
  const buf: number[] = [0];
  writeVarint(1, buf);
  writeVarint(2, buf);
  writeVarint(1, buf);
  writeVarint(heroDbf, buf);
  writeVarint(singles.length, buf);
  for (const id of singles) writeVarint(id, buf);
  writeVarint(doubles.length, buf);
  for (const id of doubles) writeVarint(id, buf);
  writeVarint(0, buf);
  return Buffer.from(buf).toString('base64');
}

const FAKE_CARDS = [
  { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  {
    id: 'CS2_029',
    dbfId: 102,
    name: '火球术',
    cost: 4,
    type: 'SPELL',
    spellSchool: 'FIRE',
    cardClass: 'MAGE',
  },
  { id: 'CS2_023', dbfId: 104, name: '奥术智慧', cost: 3, type: 'SPELL', spellSchool: 'ARCANE' },
  { id: 'CS2_062', dbfId: 105, name: '地狱烈焰', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
  { id: 'CS2_120', dbfId: 101, name: '河爪豺狼人', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
  { id: 'CS2_121', dbfId: 106, name: '霜狼步兵', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
  { id: 'TST_DRAGON', dbfId: 9001, name: '测试龙', cost: 3, type: 'MINION', races: ['DRAGON'] },
  {
    id: 'EX1_130',
    dbfId: 584,
    name: 'Noble Sacrifice',
    cost: 1,
    type: 'SPELL',
    mechanics: ['SECRET'],
  },
];

const OPP_DECK_CODE = encodeTinyDeck(8, [101, 102, 104]);

function remById(deck: { cardId: string; remaining: number }[], cardId: string): number {
  const c = deck.find((x) => x.cardId === cardId);
  assert.ok(c, `missing ${cardId}`);
  return c!.remaining;
}

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  return new Tracker(db, () => defaultSettings('zh-CN'));
}

function synthGameStart(tracker: Tracker): void {
  const raw = tracker as unknown as { onPower: (ev: unknown) => void };
  raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
}

test('重连后墓地/死亡数/法术学派/抽牌数/龙牌数保留', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=霜狼步兵 id=41 zone=PLAY zonePos=1 cardId=CS2_121 player=2] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      ...fullEntity(60, 'TST_DRAGON', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试龙 id=60 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试龙 id=60 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_062',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_023',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const before = tracker.countersVM()!;
  assert.equal(before.myMinionsDied, 1);
  assert.equal(before.oppMinionsDied, 1);
  assert.deepEqual(before.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
  assert.equal(before.myCardsDrawn, 1);
  assert.equal(before.oppCardsDrawn, 1);
  assert.equal(before.myDragonsPlayed, 1);
  assert.equal(before.myClassPlayed, 1);
  const graveBefore = tracker.graveVM();
  assert.ok(graveBefore);
  assert.equal(graveBefore!.mine.find((c) => c.cardId === 'CS2_120')?.count, 1);
  assert.equal(graveBefore!.opp.find((c) => c.cardId === 'CS2_121')?.count, 1);
  const deathSeqBefore = cs(tracker).deathSeq;
  assert.ok(deathSeqBefore > 0);

  tracker.resetSession();
  synthGameStart(tracker);

  const after = tracker.countersVM()!;
  assert.equal(after.myMinionsDied, 1, '重连不得清死亡总数');
  assert.equal(after.oppMinionsDied, 1);
  assert.deepEqual(after.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
  assert.equal(after.myCardsDrawn, 1);
  assert.equal(after.oppCardsDrawn, 1);
  assert.equal(after.myDragonsPlayed, 1);
  assert.equal(after.myClassPlayed, 1);
  const graveAfter = tracker.graveVM();
  assert.ok(graveAfter);
  assert.equal(graveAfter!.mine.find((c) => c.cardId === 'CS2_120')?.count, 1);
  assert.equal(graveAfter!.opp.find((c) => c.cardId === 'CS2_121')?.count, 1);
  assert.equal(cs(tracker).deathSeq, deathSeqBefore);
});

test('重连后对手导入牌表与 remaining 保留', () => {
  const tracker = makeTracker();
  tracker.feedPower(fixtureHeader(), false);
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  const def = decodeDeckstring(OPP_DECK_CODE);
  assert.ok(def.cards.some(([id]) => id === 101));
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const remBefore = remById(tracker.oppVM().deck, 'CS2_120');
  assert.equal(remBefore, 0, '抽到的河爪应从导入牌表扣 remaining');
  assert.equal(tracker.oppVM().deckImported, true);
  const originSize = cs(tracker).oppDeckOrigin.size;
  const debitedSize = cs(tracker).oppDeckDebited.size;
  assert.ok(originSize > 0);
  assert.ok(debitedSize > 0);

  tracker.resetSession();
  synthGameStart(tracker);

  assert.equal(tracker.oppVM().deckImported, true);
  assert.equal(remById(tracker.oppVM().deck, 'CS2_120'), remBefore);
  assert.equal(cs(tracker).oppDeckOrigin.size, originSize);
  assert.equal(cs(tracker).oppDeckDebited.size, debitedSize);
});

test('重连后对手手牌 origin 不被重判为 created', () => {
  const tracker = makeTracker();
  tracker.feedPower(fixtureHeader(), false);
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const recBefore = cs(tracker).oppHand.get(31);
  assert.ok(recBefore);
  assert.equal(recBefore!.origin, 'drawn');
  assert.equal(recBefore!.cardId, 'CS2_120');

  tracker.resetSession();
  synthGameStart(tracker);
  // 不整表还原 oppHand：断线期间对手打出的牌没有 from:'HAND' 离手事件，
  // 整表还原会留幽灵手牌；成员关系由合成重放逐张重建
  assert.equal(cs(tracker).oppHand.size, 0, '恢复后 oppHand 应为空，成员由重放重建');
  assert.equal(cs(tracker).reconnectOppHandReplay.has(31), true);

  const raw = tracker as unknown as { onPower: (ev: unknown) => void };
  cs(tracker).myPlayerId = 1;
  raw.onPower({
    type: 'zone',
    entityId: 31,
    cardId: 'CS2_120',
    controller: 2,
    from: 'CREATED',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
    synthesizedSnapshot: true,
  });
  const recAfter = cs(tracker).oppHand.get(31);
  assert.ok(recAfter);
  assert.equal(recAfter!.origin, 'drawn', '合成 CREATED→HAND 不得覆盖为 created');
  assert.equal(recAfter!.cardId, 'CS2_120');
  assert.equal(cs(tracker).reconnectOppHandReplay.has(31), false, '命中后应从保护表删除');
});

test('非重连的新对局不吸入残留快照', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker.countersVM()!.myMinionsDied, 1);
  assert.equal(tracker.oppVM().deckImported, true);

  tracker.resetSession();
  const raw = tracker as unknown as {
    reconnectHistoryState: unknown;
    onPower: (ev: unknown) => void;
  };
  assert.ok(raw.reconnectHistoryState, 'inGame reset 应留下待消费历史快照');

  // CREATE_GAME 是真实新对局，不得吞掉上一局快照
  tracker.feedPower(fixtureHeader(), false);
  assert.equal(raw.reconnectHistoryState, null);
  assert.equal(tracker.countersVM()?.myMinionsDied ?? 0, 0);
  assert.equal(tracker.graveVM(), null);
  assert.equal(tracker.oppVM().deckImported, false);
  assert.equal(cs(tracker).oppHand.size, 0);
});

test('合成重连后我方奥秘经 applySecretsZone 自愈', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(50, 'EX1_130', 'SECRET', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(cs(tracker).mySecretCards.get(50), 'EX1_130');

  tracker.resetSession();
  assert.equal(cs(tracker).mySecretCards.size, 0, 'clearAfterGame 会清空；应靠合成快照自愈');

  tracker.feedPower(
    [
      ...reconnectHeader(),
      ...fullEntity(50, 'EX1_130', 'SECRET', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    true,
  );
  assert.equal(
    cs(tracker).mySecretCards.get(50),
    'EX1_130',
    '我方奥秘对重连快照可见，ZONE=SECRET 应重新登记',
  );
});
