import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { MatchStore } from '../stats';
import { Tracker } from '../tracker';
import type { MatchRecord } from '../types';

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

/** 骨架对局：我打出 MY_SPELL，对手打出 OPP_SPELL */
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
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=MY_SPELL',
    ),
    P('    tag=ZONE value=HAND'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=My Spell id=20 zone=HAND zonePos=1 cardId=MY_SPELL player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=My Spell id=20 zone=HAND zonePos=1 cardId=MY_SPELL player=1] tag=ZONE value=PLAY ',
    ),
    P('BLOCK_END'),
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
    ),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=OPP_SPELL',
    ),
    P('    tag=ZONE value=PLAY'),
    P('BLOCK_END'),
    P('TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

function loadFakeCards(db: CardsDb): void {
  db.loadFromArray([
    { id: 'MY_SPELL', dbfId: 9001, name: '我的假法术', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
    {
      id: 'OPP_SPELL',
      dbfId: 9002,
      name: '对手假法术',
      cost: 3,
      type: 'SPELL',
      cardClass: 'WARRIOR',
    },
    { id: 'HERO_08', dbfId: 8, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 7, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  ]);
}

test('Tracker 对局结束 MatchRecord 含 myPlayed/oppPlayed 且 name 正确', () => {
  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: MatchRecord[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(fixtureLines(), false);

  assert.equal(recorded.length, 1);
  const rec = recorded[0];
  assert.ok(rec.myPlayed);
  assert.ok(rec.oppPlayed);
  assert.equal(rec.myPlayed!.length, 1);
  assert.equal(rec.myPlayed![0].cardId, 'MY_SPELL');
  assert.equal(rec.myPlayed![0].name, '我的假法术');
  assert.equal(rec.myPlayed![0].count, 1);
  assert.equal(rec.oppPlayed!.length, 1);
  assert.equal(rec.oppPlayed![0].cardId, 'OPP_SPELL');
  assert.equal(rec.oppPlayed![0].name, '对手假法术');
  assert.equal(rec.oppPlayed![0].count, 1);
  assert.equal(rec.result, 'WON');
  assert.ok(rec.timeline);
  assert.deepEqual(rec.timeline, [
    { turn: 1, side: 'me', cardId: 'MY_SPELL', name: '我的假法术' },
    { turn: 1, side: 'opp', cardId: 'OPP_SPELL', name: '对手假法术' },
  ]);
});

test('MatchStore 清洗 timeline：丢非法项、同局晚到可补全', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-timeline-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append({
    ts: 1_700_000_111_000,
    sourceKey: 'tl-1',
    result: 'WON',
    turns: 2,
    durationSec: 90,
    timeline: [
      { turn: 1, side: 'me', cardId: 'MY_SPELL', name: '我的假法术' },
      { turn: 1, side: 'nope', cardId: 'X', name: 'bad' },
      { turn: 'x', side: 'opp', cardId: 'Y', name: 'bad' },
    ],
  } as unknown as MatchRecord);
  assert.deepEqual(store.list()[0].timeline, [
    { turn: 1, side: 'me', cardId: 'MY_SPELL', name: '我的假法术' },
  ]);

  assert.equal(
    store.appendUnique({
      ts: 1_700_000_111_000,
      sourceKey: 'tl-1',
      result: 'WON',
      turns: 2,
      durationSec: 90,
      timeline: [
        { turn: 1, side: 'me', cardId: 'MY_SPELL', name: '我的假法术' },
        { turn: 2, side: 'opp', cardId: 'OPP_SPELL', name: '对手假法术' },
      ],
    }),
    false,
  );
  assert.deepEqual(store.list()[0].timeline, [
    { turn: 1, side: 'me', cardId: 'MY_SPELL', name: '我的假法术' },
    { turn: 2, side: 'opp', cardId: 'OPP_SPELL', name: '对手假法术' },
  ]);
});

test('MatchStore.setNote 落盘后新实例读回', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-matches-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  const ts = 1_700_000_000_000;
  store.append({
    ts,
    result: 'WON',
    turns: 8,
    durationSec: 120,
  });

  assert.equal(store.setNote(`ts:${ts}`, '这局关键了'), true);
  assert.equal(store.setNote('ts:999', 'missing'), false);

  const reloaded = new MatchStore(file);
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].note, '这局关键了');
  assert.equal(reloaded.list()[0].ts, ts);
});
