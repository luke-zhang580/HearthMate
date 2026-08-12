import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { decodeDeckstring } from '../deckstring';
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

/** 最小开局骨架：我方 PlayerID=1，对手=2，对手手牌实体 30 / 牌库实体 31 */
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
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 对手暗抽实体 30 进手牌
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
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

/** 测试用：编码极小卡组（全走 singles 列表） */
function encodeTinyDeck(heroDbf: number, singles: number[]): string {
  const buf: number[] = [0];
  writeVarint(1, buf); // version
  writeVarint(2, buf); // format standard
  writeVarint(1, buf);
  writeVarint(heroDbf, buf);
  writeVarint(singles.length, buf);
  for (const id of singles) writeVarint(id, buf);
  writeVarint(0, buf); // doubles
  writeVarint(0, buf); // n-ofs
  return Buffer.from(buf).toString('base64');
}

const FAKE_CARDS = [
  { id: 'HERO_01', dbfId: 7, name: '加尔鲁什·地狱咆哮', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'CS2_120', dbfId: 101, name: '河爪豺狼人', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
  { id: 'CS2_029', dbfId: 102, name: '火球术', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
  { id: 'CS2_030', dbfId: 103, name: '冰霜新星', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
];

const OPP_DECK_CODE = encodeTinyDeck(7, [101, 102, 103]);

function remById(deck: { cardId: string; remaining: number }[], cardId: string): number {
  const c = deck.find((x) => x.cardId === cardId);
  assert.ok(c, `missing ${cardId}`);
  return c!.remaining;
}

test('encodeTinyDeck roundtrip', () => {
  const def = decodeDeckstring(OPP_DECK_CODE);
  assert.deepEqual(
    def.cards.map(([id, n]) => [id, n]).sort((a, b) => a[0] - b[0]),
    [
      [101, 1],
      [102, 1],
      [103, 1],
    ],
  );
});

test('opp deck: play + mill deduct remaining; import-after-play; clear + gameStart', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureLines(), false);
  assert.equal(tracker.oppVM().deckImported, false);
  assert.deepEqual(tracker.oppVM().deck, []);

  assert.equal(tracker.importOpponentDeck('not a deck'), 'invalid');
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);

  let opp = tracker.oppVM();
  assert.equal(opp.deckImported, true);
  assert.equal(opp.deck.length, 3);
  assert.equal(remById(opp.deck, 'CS2_120'), 1);
  assert.equal(remById(opp.deck, 'CS2_029'), 1);
  assert.equal(remById(opp.deck, 'CS2_030'), 1);

  // 对手打出河爪豺狼人（HAND→PLAY）
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );

  // 从牌库磨掉火球术（DECK→GRAVEYARD 揭示）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_029',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      // SHOW 块内的 zone 变化在块结束时才发出，补一行触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );

  opp = tracker.oppVM();
  assert.equal(opp.deckImported, true);
  assert.equal(remById(opp.deck, 'CS2_120'), 0);
  assert.equal(remById(opp.deck, 'CS2_029'), 0);
  assert.equal(remById(opp.deck, 'CS2_030'), 1);

  // 先打出后导入：新局
  const tracker2 = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker2.feedPower(fixtureLines(), false);
  tracker2.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_030',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker2.oppVM().played[0]?.cardId, 'CS2_030');
  assert.equal(tracker2.importOpponentDeck(OPP_DECK_CODE), null);
  const after = tracker2.oppVM();
  assert.equal(after.deckImported, true);
  assert.equal(remById(after.deck, 'CS2_030'), 0);
  assert.equal(remById(after.deck, 'CS2_120'), 1);
  assert.equal(remById(after.deck, 'CS2_029'), 1);

  tracker2.clearOpponentDeck();
  assert.equal(tracker2.oppVM().deckImported, false);
  assert.deepEqual(tracker2.oppVM().deck, []);

  // 再导入后 gameStart 应清空
  assert.equal(tracker2.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker2.oppVM().deckImported, true);
  tracker2.feedPower([P('CREATE_GAME')], false);
  assert.equal(tracker2.oppVM().deckImported, false);
  assert.deepEqual(tracker2.oppVM().deck, []);
});
