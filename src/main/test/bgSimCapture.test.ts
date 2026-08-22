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
  assert.equal(
    bg!.heroes.find((h) => h.isMine)?.heroCardId,
    'TB_BaconShop_HERO_01',
    'VM 必须显式标出我方英雄，重摆不得按排序误选其他玩家',
  );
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
  assert.equal(plain!.venomous, true, 'VENOMOUS 必须保持一次性毒性语义');
  assert.equal(plain!.poisonous, undefined, 'VENOMOUS 不得升级为永久 POISONOUS');

  assert.ok(bg!.simResult, 'expected simResult');
  assert.ok(typeof bg!.simResult!.win === 'number');
  assert.ok(typeof bg!.simResult!.tie === 'number');
  assert.ok(typeof bg!.simResult!.loss === 'number');
  assert.equal(
    bg!.simResult!.trinketsUnknown,
    true,
    '对手饰品日志不可见、无法证明不存在：所有出概率的结果必须标注乐观偏差（P3-31）',
  );
  assert.equal(bg!.simResult!.lethalFor, undefined, '大厅存活人数不完整时不得忽略伤害上限报致死率');
  assert.equal(bg!.simResult!.lethalAgainst, undefined);
  const sum = bg!.simResult!.win + bg!.simResult!.tie + bg!.simResult!.loss;
  assert.ok(sum >= 99 && sum <= 101, `percentages should ~100, got ${sum}`);
});

test('tracker: 首攻前独立战斗 tag / CHANGE_ENTITY 立即刷新实时对手快照', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'BG_OPP_A', dbfId: 9101, name: '旧随从', cost: 2, type: 'MINION' },
    { id: 'BG_OPP_B', dbfId: 9102, name: '新随从', cost: 3, type: 'MINION' },
  ]);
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
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ATK: 3, HEALTH: 3 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const opponentBoard = () =>
    tracker.bgVM()!.heroes.find((hero) => !hero.isMine && hero.lastBoard?.length)?.lastBoard;
  assert.equal(opponentBoard()?.[0]?.atk, 3);

  tracker.feedPower([P('TAG_CHANGE Entity=50 tag=ATK value=8')], false);
  assert.equal(opponentBoard()?.[0]?.atk, 8);

  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=Old id=50 zone=PLAY zonePos=1 cardId=BG_OPP_A player=2] CardID=BG_OPP_B',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(opponentBoard()?.[0]?.cardId, 'BG_OPP_B');
});

test('tracker: 快照携带 techLevel（卡库）与 CLEAVE/MEGA_WINDFURY（战斗 tag）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'BG_MY_CLEAVE', dbfId: 9001, name: '顺劈者', cost: 3, type: 'MINION', techLevel: 3 },
    { id: 'BG_OPP_MWF', dbfId: 9002, name: '超风怒者', cost: 5, type: 'MINION', techLevel: 5 },
  ]);
  const tracker = new Tracker(db, () => ({ ...defaultSettings('zh-CN'), showBgSim: true }));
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
      // 我方随从：顺劈
      ...fullEntity(20, 'BG_MY_CLEAVE', 'PLAY', 1, 'MINION', { ATK: 4, HEALTH: 4, CLEAVE: 1 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      // 对手随从：超级风怒
      ...fullEntity(50, 'BG_OPP_MWF', 'PLAY', 2, 'MINION', { ATK: 6, HEALTH: 6, MEGA_WINDFURY: 1 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=6'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );

  const bg = tracker.bgVM();
  assert.ok(bg);
  const mineCard = bg!.myCombatBoard?.cards.find((c) => c.cardId === 'BG_MY_CLEAVE');
  assert.ok(mineCard);
  assert.equal(mineCard!.cleave, true);
  assert.equal(mineCard!.techLevel, 3, 'techLevel 取自 CardsDb');

  const withBoard = bg!.heroes.find((h) => h.lastBoard && h.lastBoard.length > 0);
  assert.ok(withBoard);
  const oppCard = withBoard!.lastBoard!.find((c) => c.cardId === 'BG_OPP_MWF');
  assert.ok(oppCard);
  assert.equal(oppCard!.megaWindfury, true);
  assert.equal(oppCard!.windfury, true, '超级风怒同时视为风怒');
  assert.equal(oppCard!.techLevel, 5);

  // 双方阵容齐备 → commit 时同步产出模拟结果，且百分比相加恰为 100（最大余数法）
  assert.ok(bg!.simResult);
  const sum = bg!.simResult!.win + bg!.simResult!.tie + bg!.simResult!.loss;
  assert.equal(sum, 100);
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
