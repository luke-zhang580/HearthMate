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

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'BG27_Anomaly_000',
      dbfId: 101954,
      name: '假异常·金钱大战',
      cost: 0,
      type: 'BATTLEGROUND_ANOMALY',
      set: 'BATTLEGROUNDS',
    },
    {
      id: 'BG30_MagicItem_301',
      dbfId: 110001,
      name: '假饰品·永恒肖像',
      cost: 0,
      type: 'BATTLEGROUND_TRINKET',
      set: 'BATTLEGROUNDS',
    },
    {
      id: 'BG30_MagicItem_403',
      dbfId: 110002,
      name: '假饰品·铁炉堡锻砧',
      cost: 0,
      type: 'BATTLEGROUND_TRINKET',
      set: 'BATTLEGROUNDS',
    },
    {
      id: 'BG22_401',
      dbfId: 220401,
      name: '假野兽随从',
      cost: 1,
      type: 'MINION',
      races: ['BEAST'],
      set: 'BATTLEGROUNDS',
    },
    {
      id: 'BGS_017',
      dbfId: 220402,
      name: '假鱼人随从',
      cost: 2,
      type: 'MINION',
      races: ['MURLOC'],
      set: 'BATTLEGROUNDS',
    },
    {
      id: 'TB_BaconShop_HERO_01',
      dbfId: 1,
      name: '我方英雄',
      cost: 0,
      type: 'HERO',
    },
    {
      id: 'TB_BaconShop_HERO_02',
      dbfId: 2,
      name: '对手英雄',
      cost: 0,
      type: 'HERO',
    },
  ]);
  return db;
}

/** 合成战棋开局：异常进 SETASIDE、我方饰品进 PLAY、对手饰品、随从带种族 */
function bgEnvFixture(): string[] {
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
    // GameType 尽早出现，便于后续 zone/tag 走战棋路径
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=3459'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=Rival#1'),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    // 异常 → SETASIDE（亦可在 GameType 之前；此处放后面便于阅读）
    ...fullEntity(20, 'BG27_Anomaly_000', 'SETASIDE', 1, 'BATTLEGROUND_ANOMALY'),
    // 我方饰品 → PLAY
    ...fullEntity(21, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
    ...fullEntity(22, 'BG30_MagicItem_403', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
    // 对手饰品（日志可见时挂到英雄）
    ...fullEntity(23, 'BG30_MagicItem_301', 'PLAY', 2, 'BATTLEGROUND_TRINKET'),
    // 本局已见随从 → 种族渐进集合
    ...fullEntity(50, 'BG22_401', 'PLAY', 2, 'MINION'),
    ...fullEntity(51, 'BGS_017', 'HAND', 1, 'MINION'),
    // 收尾 closePending
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
}

test('tracker: BG env anomaly + myTrinkets + seenRaces + opp hero trinkets', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(bgEnvFixture(), false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(bg!.anomaly);
  assert.equal(bg!.anomaly!.cardId, 'BG27_Anomaly_000');
  assert.equal(bg!.anomaly!.name, '假异常·金钱大战');

  assert.ok(bg!.myTrinkets);
  assert.equal(bg!.myTrinkets!.length, 2);
  const myIds = bg!.myTrinkets!.map((t) => t.cardId).sort();
  assert.deepEqual(myIds, ['BG30_MagicItem_301', 'BG30_MagicItem_403'].sort());

  assert.ok(bg!.seenRaces);
  assert.deepEqual(bg!.seenRaces, ['BEAST', 'MURLOC']);

  const opp = bg!.heroes.find((h) => h.heroCardId === 'TB_BaconShop_HERO_02');
  assert.ok(opp);
  assert.ok(opp!.trinkets && opp!.trinkets.length >= 1);
  assert.equal(opp!.trinkets![0].cardId, 'BG30_MagicItem_301');
});

test('tracker: ranked game bgVM null (no env)', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO', { HEALTH: 30 }),
      ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO', { HEALTH: 30 }),
      // 即便日志里出现「像」异常 id，非战棋局也不进 bgVM
      ...fullEntity(20, 'BG27_Anomaly_000', 'SETASIDE', 1, 'BATTLEGROUND_ANOMALY'),
      G('GameType=GT_RANKED'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Opp#1'),
    ],
    false,
  );
  assert.equal(tracker.bgVM(), null);
});

test('tracker: BG without anomaly/trinket → env fields absent', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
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
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.equal(bg!.anomaly, undefined);
  assert.equal(bg!.myTrinkets, undefined);
  assert.equal(bg!.seenRaces, undefined);
});
