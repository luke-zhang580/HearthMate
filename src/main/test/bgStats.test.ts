import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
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
  extraTags: Record<string, string | number> = {},
): string[] {
  const lines = [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
  for (const [k, v] of Object.entries(extraTags)) {
    lines.push(P(`    tag=${k} value=${v}`));
  }
  return lines;
}

/** 合成战棋对局：骨架 + PLAYER_LEADERBOARD_PLACE + PLAYSTATE/STATE COMPLETE 结束 */
function bgMatchLines(myPlace: number): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=1'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=2'),
    P('    Player EntityID=4 PlayerID=3 GameAccountId=[hi=1 lo=4]'),
    P('        tag=CONTROLLER value=3'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=3'),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', {
      HEALTH: 40,
      ARMOR: 5,
      DAMAGE: 0,
    }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 10,
    }),
    ...fullEntity(12, 'BG21_HERO_000', 'PLAY', 3, 'HERO', {
      HEALTH: 40,
      ARMOR: 2,
      DAMAGE: 0,
    }),
    G('BuildNumber=244584'),
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=3459'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    G('PlayerID=3, PlayerName=RivalB#2'),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P(`TAG_CHANGE Entity=2 tag=PLAYER_LEADERBOARD_PLACE value=${myPlace} `),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_LEADERBOARD_PLACE value=1 '),
    P('TAG_CHANGE Entity=4 tag=PLAYER_TECH_LEVEL value=4 '),
    P('TAG_CHANGE Entity=4 tag=PLAYER_LEADERBOARD_PLACE value=3 '),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    // 结束：PLAYSTATE + STATE COMPLETE（触发 onMatch）
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

function rankedMatchLines(): string[] {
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
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=Opp#1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    P('TAG_CHANGE Entity=Opp#1 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

function loadFakeCards(db: CardsDb): void {
  db.loadFromArray([
    {
      id: 'TB_BaconShop_HERO_01',
      dbfId: 58001,
      name: '假战棋英雄甲',
      cost: 0,
      type: 'HERO',
      cardClass: 'NEUTRAL',
    },
    {
      id: 'TB_BaconShop_HERO_02',
      dbfId: 58002,
      name: '假战棋英雄乙',
      cost: 0,
      type: 'HERO',
      cardClass: 'NEUTRAL',
    },
    {
      id: 'BG21_HERO_000',
      dbfId: 58003,
      name: '假战棋英雄丙',
      cost: 0,
      type: 'HERO',
      cardClass: 'NEUTRAL',
    },
    { id: 'HERO_08', dbfId: 8, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 7, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  ]);
}

test('战棋局 onMatch 含 bgPlace/bgHeroCardId，前四记 WON', () => {
  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: MatchRecord[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(bgMatchLines(2), false);

  assert.equal(recorded.length, 1);
  const rec = recorded[0]!;
  assert.equal(rec.bgPlace, 2);
  assert.equal(rec.bgHeroCardId, 'TB_BaconShop_HERO_01');
  assert.equal(rec.bgHeroName, '假战棋英雄甲');
  assert.equal(rec.result, 'WON'); // place=2 ≤4
  assert.equal(rec.gameType, 'GT_BATTLEGROUNDS');
});

test('战棋局名次>4 记 LOST', () => {
  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: MatchRecord[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(bgMatchLines(6), false);

  assert.equal(recorded.length, 1);
  assert.equal(recorded[0]!.bgPlace, 6);
  assert.equal(recorded[0]!.result, 'LOST');
});

test('非战棋局记录无 bgPlace', () => {
  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: MatchRecord[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(rankedMatchLines(), false);

  assert.equal(recorded.length, 1);
  assert.equal(recorded[0]!.bgPlace, undefined);
  assert.equal(recorded[0]!.bgHeroCardId, undefined);
  assert.equal(recorded[0]!.result, 'WON');
});
