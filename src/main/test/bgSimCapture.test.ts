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

test('tracker: BG combat snap carries atk/health/keywords + simResult', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => ({ ...defaultSettings('zh-CN'), showBgSim: true }));

  const lines = [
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
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 0,
    }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 0,
    }),
    G('BuildNumber=244584'),
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=3459'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
    // 我方随从：剧毒 + 圣盾
    ...fullEntity(20, 'BG_MY_POISON', 'PLAY', 1, 'MINION', {
      ATK: 5,
      HEALTH: 4,
      DAMAGE: 1,
      POISONOUS: 1,
      DIVINE_SHIELD: 1,
    }),
    ...fullEntity(21, 'BG_MY_TAUNT', 'PLAY', 1, 'MINION', {
      ATK: 2,
      HEALTH: 6,
      TAUNT: 1,
      REBORN: 1,
    }),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    // 对手随从：风怒
    ...fullEntity(50, 'BG_OPP_WF', 'PLAY', 2, 'MINION', {
      ATK: 3,
      HEALTH: 3,
      WINDFURY: 1,
    }),
    ...fullEntity(51, 'BG_OPP_PLAIN', 'PLAY', 2, 'MINION', {
      ATK: 1,
      HEALTH: 8,
      DAMAGE: 2,
      VENOMOUS: 1,
    }),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=6'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
  tracker.feedPower(lines, false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(bg!.myCombatBoard);
  const mine = bg!.myCombatBoard!.cards;
  assert.equal(mine.length, 2);

  const poison = mine.find((c) => c.cardId === 'BG_MY_POISON');
  assert.ok(poison);
  assert.equal(poison!.atk, 5);
  assert.equal(poison!.health, 3, 'HEALTH 4 - DAMAGE 1');
  assert.equal(poison!.poisonous, true);
  assert.equal(poison!.divineShield, true);

  const taunt = mine.find((c) => c.cardId === 'BG_MY_TAUNT');
  assert.ok(taunt);
  assert.equal(taunt!.taunt, true);
  assert.equal(taunt!.reborn, true);
  assert.equal(taunt!.atk, 2);
  assert.equal(taunt!.health, 6);

  const withBoard = bg!.heroes.find((h) => h.lastBoard && h.lastBoard.length > 0);
  assert.ok(withBoard);
  const opp = withBoard!.lastBoard!;
  assert.equal(opp.length, 2);
  const wf = opp.find((c) => c.cardId === 'BG_OPP_WF');
  assert.ok(wf);
  assert.equal(wf!.windfury, true);
  assert.equal(wf!.atk, 3);
  assert.equal(wf!.health, 3);
  const plain = opp.find((c) => c.cardId === 'BG_OPP_PLAIN');
  assert.ok(plain);
  assert.equal(plain!.health, 6, 'HEALTH 8 - DAMAGE 2');
  assert.equal(plain!.poisonous, true, 'VENOMOUS → poisonous');

  assert.ok(bg!.simResult, 'expected simResult');
  assert.ok(typeof bg!.simResult!.win === 'number');
  assert.ok(typeof bg!.simResult!.tie === 'number');
  assert.ok(typeof bg!.simResult!.loss === 'number');
  const sum = bg!.simResult!.win + bg!.simResult!.tie + bg!.simResult!.loss;
  assert.ok(sum >= 99 && sum <= 101, `percentages should ~100, got ${sum}`);
});

test('tracker: showBgSim=false → no simResult percentages', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => ({ ...defaultSettings('zh-CN'), showBgSim: false }));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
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
      G('PlayerID=2, PlayerName=RivalA#1'),
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.equal(bg!.simResult, null);
});
