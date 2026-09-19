import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { constructedHeroVitalField, schoolsToList, Tracker } from '../tracker';
import {
  fullEntity,
  G,
  gameHeader,
  L,
  minimalGameHeader,
  mulliganToTurn1,
  P,
  rankedGameInfo,
} from './fixtures/powerLog';
import { makeCode } from './fixtures/deckstring';

/** 开局到 MAIN_READY + TURN=1 + 我方当前玩家 */
function fixtureHeader(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'HAND', 2, 'INVALID'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    ...fullEntity(41, 'CS2_121', 'PLAY', 2, 'MINION'),
    ...rankedGameInfo(),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 调度抽牌（不应计入 myCardsDrawn）
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    // 镜像实体：真·法师奥秘（SPELL + SECRET）。此前这张牌压根没进夹具卡牌库，
    // 「我方盖下奥秘列出名字」那条是靠「查不到就收下」蒙过去的，证明不了正路。
    { id: 'EX1_294', dbfId: 1099, name: '镜像实体', cost: 3, type: 'SPELL', mechanics: ['SECRET'] },
    {
      id: 'CS2_029',
      dbfId: 1001,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      spellSchool: 'FIRE',
      cardClass: 'MAGE',
    },
    { id: 'CS2_023', dbfId: 1002, name: '奥术智慧', cost: 3, type: 'SPELL', spellSchool: 'ARCANE' },
    { id: 'CS2_062', dbfId: 1003, name: '地狱烈焰', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
    { id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' },
    { id: 'CS2_121', dbfId: 2002, name: '霜狼步兵', cost: 2, type: 'MINION' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
    { id: 'TST_DRAGON', dbfId: 9001, name: '测试龙', cost: 3, type: 'MINION', races: ['DRAGON'] },
    { id: 'TST_BEAST', dbfId: 9002, name: '测试兽', cost: 2, type: 'MINION', races: ['BEAST'] },
    { id: 'ONY_005', dbfId: 71684, name: 'Kazakusan', cost: 8, type: 'MINION' },
    { id: 'CORE_TOY_385', dbfId: 103529, name: 'Timewinder Zarimi', cost: 5, type: 'MINION' },
    { id: 'WW_001', dbfId: 98762, name: 'Kobold Miner', cost: 2, type: 'MINION' },
    { id: 'LOE_111', dbfId: 2999, name: 'Excavated Evil', cost: 5, type: 'SPELL' },
    { id: 'END_005', dbfId: 121060, name: 'Bygone Echoes', cost: 4, type: 'SPELL' },
    { id: 'DED_524', dbfId: 65704, name: 'Multicaster', cost: 4, type: 'MINION' },
    { id: 'BOT_283', dbfId: 48472, name: 'Pogo-Hopper', cost: 1, type: 'MINION' },
    { id: 'BT_025', dbfId: 56554, name: 'Libram of Wisdom', cost: 2, type: 'SPELL' },
    { id: 'TSC_955t', dbfId: 73470, name: 'Abyssal Curse', cost: 2, type: 'SPELL' },
    { id: 'BAR_074', dbfId: 63080, name: 'Far Watch Post', cost: 2, type: 'MINION' },
    {
      id: 'EX1_130',
      dbfId: 584,
      name: 'Noble Sacrifice',
      cost: 1,
      type: 'SPELL',
      mechanics: ['SECRET'],
    },
    { id: 'CS2_089', dbfId: 291, name: 'Holy Light', cost: 2, type: 'SPELL', spellSchool: 'HOLY' },
    {
      id: 'SC_403a',
      dbfId: 111001,
      name: 'Starship Piece',
      cost: 2,
      type: 'MINION',
      mechanics: ['STARSHIP'],
    },
    // ---- 2026-09 扩充计数器夹具卡 ----
    {
      id: 'RLK_825',
      dbfId: 90001,
      name: '哮雷龙鹰',
      cost: 4,
      type: 'MINION',
      cardClass: 'HUNTER',
      races: ['BEAST'],
    },
    {
      id: 'DS1_184',
      dbfId: 90004,
      name: '追踪术',
      cost: 1,
      type: 'SPELL',
      cardClass: 'HUNTER',
      mechanics: ['DISCOVER'],
    },
    {
      id: 'WW_025',
      dbfId: 90006,
      name: '艾泽里特巨人',
      cost: 8,
      type: 'MINION',
      races: ['ELEMENTAL'],
    },
    {
      id: 'TST_PIRATE',
      dbfId: 90007,
      name: '测试海盗',
      cost: 1,
      type: 'MINION',
      races: ['PIRATE'],
    },
    { id: 'EX1_158t', dbfId: 90008, name: '树人', cost: 2, type: 'MINION' },
    { id: 'TTN_900t', dbfId: 90009, name: '土灵魔像', cost: 2, type: 'MINION' },
    {
      id: 'REV_845',
      dbfId: 90010,
      name: '不稳定的骷髅',
      cost: 2,
      type: 'MINION',
      races: ['UNDEAD'],
    },
    { id: 'SW_075', dbfId: 90011, name: '艾尔文野猪', cost: 1, type: 'MINION', races: ['BEAST'] },
    { id: 'YOG_514', dbfId: 90012, name: '混乱触须', cost: 1, type: 'MINION' },
    {
      id: 'BT_020',
      dbfId: 90018,
      name: '奥尔多侍从',
      cost: 1,
      type: 'MINION',
      cardClass: 'PALADIN',
    },
    {
      id: 'BT_026',
      dbfId: 90019,
      name: '奥尔多真理追寻者',
      cost: 5,
      type: 'MINION',
      cardClass: 'PALADIN',
    },
    {
      id: 'GDB_721',
      dbfId: 90020,
      name: '星际旅行者',
      cost: 4,
      type: 'MINION',
      cardClass: 'PALADIN',
    },
    { id: 'REV_290', dbfId: 90021, name: '墓地', cost: 3, type: 'LOCATION' },
    {
      id: 'ETC_073',
      dbfId: 90024,
      name: '押韵狂人',
      cost: 3,
      type: 'MINION',
      cardClass: 'ROGUE',
      mechanics: ['COMBO', 'RUSH'],
    },
    { id: 'CS2_108', dbfId: 90025, name: '斩杀', cost: 2, type: 'SPELL', cardClass: 'WARRIOR' },
  ]);
  return new Tracker(db, () => defaultSettings('zh-CN'));
}

test('counters: FATIGUE tag → countersVM fatigue', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=Me#123 tag=FATIGUE value=2'),
      P('TAG_CHANGE Entity=3 tag=FATIGUE value=1'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myFatigue, 2);
  assert.equal(c!.oppFatigue, 1);
});

test('counters: minion PLAY→GRAVEYARD both sides', () => {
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
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myMinionsDied, 1);
  assert.equal(c!.oppMinionsDied, 1);
  assert.equal(c!.myMinionsDiedThisTurn, 1);
  assert.equal(c!.oppMinionsDiedThisTurn, 1);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myMinionsDied, 1);
  assert.equal(tracker.countersVM()!.myMinionsDiedThisTurn, 0, '翻边后本回合阵亡清零');
});

test('gameVM：构筑英雄 HEALTH/DAMAGE/ARMOR', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=10 tag=HEALTH value=30 '),
      P('TAG_CHANGE Entity=10 tag=DAMAGE value=5 '),
      P('TAG_CHANGE Entity=10 tag=ARMOR value=2 '),
      P('TAG_CHANGE Entity=11 tag=HEALTH value=30 '),
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=0 '),
    ],
    false,
  );
  const g = tracker.gameVM();
  assert.equal(g.myHeroHp, 25);
  assert.equal(g.myHeroArmor, 2);
  assert.equal(g.oppHeroHp, 30);
  assert.equal(g.oppHeroArmor, 0);
});

test('gameVM：手牌英雄牌印刷血甲不得盖掉场上英雄', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=10 tag=HEALTH value=30 '),
      P('TAG_CHANGE Entity=10 tag=DAMAGE value=9 '),
      P('TAG_CHANGE Entity=10 tag=ARMOR value=4 '),
      ...fullEntity(80, 'ICC_830', 'HAND', 1, 'HERO', { HEALTH: 11, ARMOR: 5, DAMAGE: 0 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const g = tracker.gameVM();
  assert.equal(g.myHeroHp, 21, '仍是场上英雄 30−9');
  assert.equal(g.myHeroArmor, 4);
});

test('gameVM：换英雄后血甲跟新实体，不与旧 DAMAGE 拼接', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=10 tag=HEALTH value=30 '),
      P('TAG_CHANGE Entity=10 tag=DAMAGE value=9 '),
      P('TAG_CHANGE Entity=10 tag=ARMOR value=4 '),
      P('TAG_CHANGE Entity=2 tag=HERO_ENTITY value=80 '),
      ...fullEntity(80, 'ICC_830', 'PLAY', 1, 'HERO', { HEALTH: 30, ARMOR: 5, DAMAGE: 0 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const g = tracker.gameVM();
  assert.equal(g.myHeroHp, 30);
  assert.equal(g.myHeroArmor, 5);
});

test('boardVM：构筑场上随从 ATK/HP/嘲讽', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=40 tag=ATK value=4 '),
      P('TAG_CHANGE Entity=40 tag=HEALTH value=5 '),
      P('TAG_CHANGE Entity=40 tag=DAMAGE value=1 '),
      P('TAG_CHANGE Entity=40 tag=TAUNT value=1 '),
      P('TAG_CHANGE Entity=40 tag=STEALTH value=1 '),
      P('TAG_CHANGE Entity=40 tag=WINDFURY value=1 '),
    ],
    false,
  );
  const mine = tracker.boardVM()?.mine.find((m) => m.entityId === 40);
  assert.ok(mine);
  assert.equal(mine!.atk, 4);
  assert.equal(mine!.health, 4);
  assert.equal(mine!.taunt, true);
  assert.equal(mine!.stealth, true);
  assert.equal(mine!.windfury, true);
});

test('boardVM：沉默/免疫/无法攻击/超级风怒/泰坦技能', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=40 tag=SILENCED value=1 '),
      P('TAG_CHANGE Entity=40 tag=IMMUNE value=1 '),
      P('TAG_CHANGE Entity=40 tag=CANT_ATTACK value=1 '),
      P('TAG_CHANGE Entity=40 tag=MEGA_WINDFURY value=1 '),
      P('TAG_CHANGE Entity=40 tag=TITAN_ABILITY_USED_1 value=1 '),
      P('TAG_CHANGE Entity=40 tag=TITAN_ABILITY_USED_3 value=1 '),
    ],
    false,
  );
  const mine = tracker.boardVM()?.mine.find((m) => m.entityId === 40);
  assert.ok(mine);
  assert.equal(mine!.silenced, true);
  assert.equal(mine!.immune, true);
  assert.equal(mine!.cantAttack, true);
  assert.equal(mine!.windfury, true);
  assert.equal(mine!.titanUsed, 2);
});

test('counters: 灌注与星舰减费', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=2 tag=IMBUES_THIS_GAME value=4'),
      P('TAG_CHANGE Entity=2 tag=STARSHIP_LAUNCH_COST_DISCOUNT value=3'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c.myImbue, 4);
  assert.equal(c.myStarship, 3);
});

test('gameVM：构筑当前法力 RESOURCES − RESOURCES_USED', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=2 tag=RESOURCES value=4 '),
      P('TAG_CHANGE Entity=2 tag=RESOURCES_USED value=1 '),
      P('TAG_CHANGE Entity=2 tag=MAXRESOURCES value=10 '),
    ],
    false,
  );
  assert.equal(tracker.gameVM().myMana, 3);
  assert.equal(tracker.gameVM().myManaMax, 4);
  assert.equal(tracker.countersVM()!.myMaxResources, 10);
});

test('gameVM：构筑英雄 ATK 与法术伤害', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=10 tag=ATK value=5 '),
      P('TAG_CHANGE Entity=2 tag=CURRENT_SPELLPOWER value=2 '),
      P('TAG_CHANGE Entity=10 tag=CURRENT_SPELLPOWER value=3 '),
      P('TAG_CHANGE Entity=11 tag=ATK value=3 '),
    ],
    false,
  );
  const g = tracker.gameVM();
  assert.equal(g.myHeroAtk, 5);
  assert.equal(g.mySpellPower, 3, '英雄实体后到的法伤覆盖玩家实体');
  assert.equal(g.oppHeroAtk, 3);
  assert.equal(tracker.countersVM()!.myBoardAtk, 0, '英雄攻击不得灌入场面攻');
  assert.ok(g.matchStartedAt && g.matchStartedAt <= Date.now() + 5000);
});

test('tracker：我方盖下奥秘记入 mySecretCards', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(80, 'EX1_294', 'HAND', 1, 'SPELL'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=镜像实体 id=80 zone=HAND zonePos=1 cardId=EX1_294 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=镜像实体 id=80 zone=HAND zonePos=1 cardId=EX1_294 player=1] tag=ZONE value=SECRET ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.ok([...tracker.debugSessions().cs.mySecretCards.values()].includes('EX1_294'));
});

test('deckVM：turn>1 不再输出当前手牌（悬浮层已不展示）', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().turn, 2);
  assert.equal(tracker.deckVM()?.mulliganHand, undefined);
  assert.equal('hand' in (tracker.deckVM() ?? {}), false);
  assert.ok(tracker.debugSessions().cs.myHand.size > 0);
});

test('counters: spell schools on play (mine + opp)', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 我打出火球
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      // 对手打出奥术智慧
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_023',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.deepEqual(c!.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
  assert.deepEqual(c!.oppSpellSchools, [{ school: 'ARCANE', count: 1 }]);
  assert.equal(c!.myClassPlayed, 1, '法师打出火球计入职业牌');
  assert.equal(c!.oppClassPlayed, 0, '对手奥术智慧无 cardClass 不计');
  assert.deepEqual(
    schoolsToList(
      new Map([
        ['FIRE', 1],
        ['ARCANE', 2],
      ]),
    ),
    [
      { school: 'ARCANE', count: 2 },
      { school: 'FIRE', count: 1 },
    ],
  );
  assert.deepEqual(schoolsToList(new Map()), []);
  assert.equal(c!.myCardsPlayedThisTurn, 1, 'PLAY 块内打出计入本回合出牌');
});

test('counters: CORE_ 复刻打出仍计入职业牌', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(60, 'CORE_CS2_029', 'HAND', 1, 'SPELL'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=60 zone=HAND zonePos=1 cardId=CORE_CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=60 zone=HAND zonePos=1 cardId=CORE_CS2_029 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myClassPlayed, 1);
  assert.deepEqual(tracker.countersVM()!.mySpellSchools, [{ school: 'FIRE', count: 1 }]);
});

test('counters: 本回合出牌数在切到对手时清零', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 1);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 0, '切到对手应清零');
});

test('counters/oppVM: myPlayerId 非 1/2（3 对 7）时对手侧仍正确', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=ZONE value=PLAY'),
      P('    Player EntityID=2 PlayerID=3 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=3'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=10'),
      P('    Player EntityID=3 PlayerID=7 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=7'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('        tag=HERO_ENTITY value=11'),
      ...fullEntity(10, 'HERO_08', 'PLAY', 3, 'HERO'),
      ...fullEntity(11, 'HERO_01', 'PLAY', 7, 'HERO'),
      ...fullEntity(20, '', 'DECK', 3, 'INVALID'),
      ...fullEntity(30, '', 'HAND', 7, 'INVALID'),
      ...fullEntity(31, '', 'DECK', 7, 'INVALID'),
      G('PlayerID=3, PlayerName=Me#123'),
      G('PlayerID=7, PlayerName=UNKNOWN HUMAN PLAYER'),
      ...mulliganToTurn1(),
      P('TAG_CHANGE Entity=Me#123 tag=FATIGUE value=2'),
      P('TAG_CHANGE Entity=3 tag=FATIGUE value=1'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myFatigue, 2);
  assert.equal(c!.oppFatigue, 1, 'oppId 不应写死 1↔2');

  const opp = tracker.oppVM();
  assert.equal(opp.klass, 'WARRIOR', '对手职业按唯一非我 playerId 解析');
  assert.equal(opp.handSize, 1);
  assert.equal(opp.deckCount, 1);

  const game = tracker.gameVM();
  assert.equal(game.myClass, 'MAGE');
  assert.equal(game.myTurn, true, 'CURRENT_PLAYER 归属 playerId=3 的我方');

  const deck = tracker.deckVM();
  // 无卡组导入时 deckVM 为 null，但实时计数已在 counts 里
  assert.ok(deck === null || deck.totalRemaining === 1);
});

test('counters/oppVM: 对手未知（无英雄/疲劳信息）时 oppId 安全为 0，不猜 1↔2', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...minimalGameHeader(),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 仅我方疲劳可见；对手侧无英雄/疲劳信息
      P('TAG_CHANGE Entity=Me#123 tag=FATIGUE value=2'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myFatigue, 2);
  assert.equal(c!.oppFatigue, 0, '对手未知 → 0，不落到错误玩家');
  assert.equal(tracker.oppVM().klass, undefined, '对手职业未知不猜测');
  assert.equal(tracker.secretVM(), null);
});

test('counters: DECK→HAND draws exclude mulligan', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 对局中正常抽牌（实体 21）
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_062',
      ),
      P('    tag=ZONE value=HAND'),
      // SHOW 块内的 zone 变化在块结束时才发出，补一行触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=22 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_063',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  // fixtureHeader 里有一次调度抽牌不计，此处仅计 1
  assert.equal(c!.myCardsDrawn, 1);
  assert.equal(c!.oppCardsDrawn, 1);
});

test('counters: 构筑场上随从 ATK 汇总为双方场攻', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('FULL_ENTITY - Creating ID=50 CardID=CS2_120'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
      P('    tag=ATK value=3'),
      P('FULL_ENTITY - Creating ID=51 CardID=CS2_121'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=MINION'),
      P('    tag=ATK value=5'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  // fixtureHeader 已有 CS2_120(我) / CS2_121(对手) 在场但无 ATK tag → 0；新实体 3+5
  assert.equal(c!.myBoardAtk, 3);
  assert.equal(c!.oppBoardAtk, 5);
  tracker.feedPower([P('TAG_CHANGE Entity=50 tag=ZONE value=GRAVEYARD ')], false);
  const c2 = tracker.countersVM();
  assert.equal(c2!.myBoardAtk, 0);
  assert.equal(c2!.oppBoardAtk, 5);
});

test('counters: 真实 tag 序召唤 + 手牌入场（含 buff）都能计入场攻', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // token 直接进 PLAY：ATK 行早于 ZONE/CARDTYPE
      P('FULL_ENTITY - Creating ID=52 CardID=CS2_120'),
      P('    tag=ATK value=3'),
      P('    tag=HEALTH value=2'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
      // 手牌创建（ATK 含光环/buff=6）不得在入手时计入
      P('FULL_ENTITY - Creating ID=53 CardID=CS2_121'),
      P('    tag=ATK value=6'),
      P('    tag=ZONE value=HAND'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myBoardAtk, 3, '手牌 ATK 不计入场攻');
  tracker.feedPower([P('TAG_CHANGE Entity=53 tag=ZONE value=PLAY ')], false);
  assert.equal(tracker.countersVM()!.myBoardAtk, 9, 'HAND→PLAY 应带上手牌阶段已缓存的 ATK');
});

test('MAIN_START_TRIGGERS 在已翻边后不得改 turnStartedAt', async () => {
  const tracker = makeTracker();
  tracker.feedPower(fixtureHeader(), false);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const t0 = tracker.gameVM().turnStartedAt;
  assert.ok(t0, '翻回我方后应有思考墙钟');
  await new Promise((r) => setTimeout(r, 25));
  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS')], false);
  assert.equal(tracker.gameVM().turnStartedAt, t0, '无翻边的 MAIN_START_TRIGGERS 不得重置墙钟');
});

test('对手先手：首回合即启动思考墙钟，MAIN_START_TRIGGERS 不重置', async () => {
  const tracker = makeTracker();
  const header = fixtureHeader().slice(0, -1);
  header.push(P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'));
  tracker.feedPower(header, false);
  assert.equal(tracker.gameVM().myTurn, false);
  const t0 = tracker.gameVM().turnStartedAt;
  assert.ok(t0, '对手先手时首回合就应有思考墙钟');
  await new Promise((r) => setTimeout(r, 25));
  tracker.feedPower([P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS')], false);
  assert.equal(tracker.gameVM().turnStartedAt, t0, '无翻边的 MAIN_START_TRIGGERS 不得重置墙钟');
});

test('counters: 玩家标签尸体/挖掘/最大法力双方独立', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=Me#123 tag=CORPSES value=4'),
      P('TAG_CHANGE Entity=Me#123 tag=CORPSES_SPENT_THIS_GAME value=2'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_EXCAVATE_TIER value=3'),
      P('TAG_CHANGE Entity=Me#123 tag=MAXRESOURCES value=10'),
      P('TAG_CHANGE Entity=3 tag=CORPSES value=1'),
      P('TAG_CHANGE Entity=3 tag=CURRENT_EXCAVATE_TIER value=1'),
      P('TAG_CHANGE Entity=3 tag=MAXRESOURCES value=8'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c.myCorpses, 4);
  assert.equal(c.myCorpsesSpent, 2);
  assert.equal(c.myExcavate, 3);
  assert.equal(c.myMaxResources, 10);
  assert.equal(c.oppCorpses, 1);
  assert.equal(c.oppExcavate, 1);
  assert.equal(c.oppMaxResources, 8);
});

test('counters: 打出龙随从双方计数；本回合对手出牌在翻边后清零', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(40, 'TST_DRAGON', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试龙 id=40 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试龙 id=40 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myDragonsPlayed, 1);
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 1);
  assert.equal(tracker.countersVM()!.oppCardsPlayedThisTurn, 0, '翻边前对手本回合仍为 0');

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 0, '翻边后我方本回合清零');
  assert.equal(tracker.countersVM()!.oppCardsPlayedThisTurn, 0, '翻边后对手本回合也清零');

  tracker.feedPower(
    [
      ...fullEntity(50, 'TST_DRAGON', 'HAND', 2, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试龙 id=50 zone=HAND zonePos=1 cardId=TST_DRAGON player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试龙 id=50 zone=HAND zonePos=1 cardId=TST_DRAGON player=2] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.oppCardsPlayedThisTurn, 1);
  assert.equal(tracker.countersVM()!.oppDragonsPlayed, 1);
  assert.equal(tracker.countersVM()!.myDragonsPlayed, 1, '龙打出是本局累计');
});

test('counters: 无 PLAY 块的召唤龙不计打出；尸体标签在无英雄时仍能落到对手', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(60, 'TST_DRAGON', 'SETASIDE', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=召唤龙 id=60 zone=SETASIDE zonePos=0 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY ',
      ),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myDragonsPlayed, 0, '召唤 token 不得计入龙打出');
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 0);

  const blind = makeTracker();
  blind.feedPower(
    [
      ...minimalGameHeader(),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=FATIGUE value=1'),
      P('TAG_CHANGE Entity=3 tag=CORPSES value=5'),
    ],
    false,
  );
  assert.equal(blind.countersVM()!.myFatigue, 1);
  assert.equal(blind.countersVM()!.oppCorpses, 5, '无英雄时尸体标签仍应按唯一非我 playerId 展示');
});

test('counters: 核实协同卡 Auto 白名单；CORE_ 归一化；名字撞车不误入', () => {
  const withDragon = makeTracker();
  assert.equal(withDragon.importDeck(makeCode({ heroes: [7], x1: [103529] })), null);
  withDragon.feedPower(fixtureHeader(), false);
  const dragonVm = withDragon.countersVM()!;
  assert.equal(dragonVm.myDragonsSynergy, true, 'CORE_TOY_385 应命中 Zarimi');
  assert.equal(dragonVm.myExcavateSynergy, false);
  assert.equal(dragonVm.myDragonsPlayed, 0);

  const withMine = makeTracker();
  assert.equal(withMine.importDeck(makeCode({ heroes: [7], x1: [98762] })), null);
  withMine.feedPower(fixtureHeader(), false);
  assert.equal(withMine.countersVM()!.myExcavateSynergy, true);
  assert.equal(withMine.countersVM()!.myDragonsSynergy, false);

  const evil = makeTracker();
  assert.equal(evil.importDeck(makeCode({ heroes: [7], x1: [2999] })), null);
  evil.feedPower(fixtureHeader(), false);
  assert.equal(evil.countersVM()!.myExcavateSynergy, false, 'Excavated Evil 不是挖掘协同卡');

  const corpse = makeTracker();
  assert.equal(corpse.importDeck(makeCode({ heroes: [7], x1: [121060] })), null);
  corpse.feedPower(fixtureHeader(), false);
  assert.equal(corpse.countersVM()!.myCorpsesSynergy, true, 'END_005 非 DK 耗尸体应显示协同');
  assert.equal(corpse.countersVM()!.myExcavateSynergy, false);

  const school = makeTracker();
  assert.equal(school.importDeck(makeCode({ heroes: [7], x1: [65704] })), null);
  school.feedPower(fixtureHeader(), false);
  assert.equal(school.countersVM()!.mySchoolsSynergy, true, 'DED_524 Multicaster 应显示学派协同');
  assert.equal(school.countersVM()!.myCorpsesSynergy, false);
});

test('counters: gameOver 清零本回合出牌，结算画面不残留', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(40, 'TST_DRAGON', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试龙 id=40 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试龙 id=40 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 1);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.countersVM()?.myCardsPlayedThisTurn ?? 0, 0);
  assert.equal(tracker.countersVM()?.oppCardsPlayedThisTurn ?? 0, 0);
});

test('counters：过载标签进入 VM', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=2 tag=OVERLOAD_OWED value=2 '),
      P('TAG_CHANGE Entity=2 tag=OVERLOAD_LOCKED value=1 '),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myOverloadOwed, 2);
  assert.equal(c!.myOverloadLocked, 1);
});

test('counters：英雄技能次数与万灵节种族', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=2 tag=NUM_TIMES_HERO_POWER_USED_THIS_GAME value=2 '),
      ...fullEntity(70, 'TST_BEAST', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试兽 id=70 zone=HAND zonePos=1 cardId=TST_BEAST player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试兽 id=70 zone=HAND zonePos=1 cardId=TST_BEAST player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      ...fullEntity(71, 'TST_DRAGON', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=测试龙 id=71 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=测试龙 id=71 zone=HAND zonePos=1 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myHeroPower, 2);
  assert.deepEqual(c!.myTribes, ['BEAST', 'DRAGON']);
});

test('counters: 克苏恩/青玉/祈求/碎片标签 + 弹跳/圣契打出 + 手牌诅咒', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=2 tag=CTHUN_ATTACK_BUFF value=4'),
      P('TAG_CHANGE Entity=2 tag=CTHUN_HEALTH_BUFF value=2'),
      P('TAG_CHANGE Entity=2 tag=JADE_GOLEM value=3'),
      P('TAG_CHANGE Entity=2 tag=INVOKE_COUNTER value=2'),
      P('TAG_CHANGE Entity=2 tag=PLAYED_CTHUN_EYE value=1'),
      P('TAG_CHANGE Entity=2 tag=PLAYED_CTHUN_BODY value=1'),
      P('TAG_CHANGE Entity=3 tag=JADE_GOLEM value=1'),
      ...fullEntity(70, 'BOT_283', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Pogo id=70 zone=HAND zonePos=1 cardId=BOT_283 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Pogo id=70 zone=HAND zonePos=1 cardId=BOT_283 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      ...fullEntity(71, 'BT_025', 'HAND', 1, 'SPELL'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Libram id=71 zone=HAND zonePos=1 cardId=BT_025 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Libram id=71 zone=HAND zonePos=1 cardId=BT_025 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      ...fullEntity(80, 'TSC_955t', 'HAND', 2, 'SPELL'),
      P('TAG_CHANGE Entity=80 tag=TAG_SCRIPT_DATA_NUM_1 value=3'),
      ...fullEntity(81, 'TSC_955t', 'HAND', 2, 'SPELL'),
      P('TAG_CHANGE Entity=81 tag=TAG_SCRIPT_DATA_NUM_1 value=2'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c.myCthunAtk, 4);
  assert.equal(c.myCthunHp, 2);
  assert.equal(c.myJade, 3);
  assert.equal(c.oppJade, 1);
  assert.equal(c.myGalakrond, 2);
  assert.equal(c.myCthunPieces, 2);
  assert.equal(c.myPogo, 1);
  assert.equal(c.myLibram, 1);
  assert.equal(c.oppAbyssalCurse, 5, '多张诅咒回合开始伤害加总，不是取最高');
  assert.equal(c.myAbyssalCurse, 0);
});

test('constructedHeroVitalField：只认 HEALTH/DAMAGE/ARMOR', () => {
  assert.equal(constructedHeroVitalField('HEALTH'), 'health');
  assert.equal(constructedHeroVitalField('DAMAGE'), 'damage');
  assert.equal(constructedHeroVitalField('ARMOR'), 'armor');
  assert.equal(constructedHeroVitalField('ATK'), undefined);
  assert.equal(constructedHeroVitalField('PREMIUM'), undefined);
});

test('counters: 手牌诅咒缺 TAG_SCRIPT_DATA_NUM_1 时整侧隐藏', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(80, 'TSC_955t', 'HAND', 2, 'SPELL'),
      ...fullEntity(81, 'TSC_955t', 'HAND', 2, 'SPELL'),
      P('TAG_CHANGE Entity=81 tag=TAG_SCRIPT_DATA_NUM_1 value=2'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c.oppAbyssalCurse, undefined, '一侧缺数则整侧降级，不默认 1 去加总');
  assert.equal(c.myAbyssalCurse, 0);
});

test('counters: 奥秘打出 / 神圣法术 / 场上星舰零件', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(90, 'EX1_130', 'HAND', 1, 'SPELL'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Secret id=90 zone=HAND zonePos=1 cardId=EX1_130 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Secret id=90 zone=HAND zonePos=1 cardId=EX1_130 player=1] tag=ZONE value=SECRET ',
      ),
      P('BLOCK_END'),
      ...fullEntity(91, 'CS2_089', 'HAND', 1, 'SPELL'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Holy id=91 zone=HAND zonePos=1 cardId=CS2_089 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Holy id=91 zone=HAND zonePos=1 cardId=CS2_089 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
      ...fullEntity(92, 'SC_403a', 'HAND', 1, 'MINION'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Piece id=92 zone=HAND zonePos=1 cardId=SC_403a player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Piece id=92 zone=HAND zonePos=1 cardId=SC_403a player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c.mySecrets, 1);
  assert.equal(c.myHoly, 1);
  assert.equal(c.myStarshipPieces, 1);
  assert.equal(c.oppSecrets, 0);
  assert.equal(c.oppHoly, 0);
  assert.equal(c.oppStarshipPieces, 0);
});

test('gameVM：佣兵模式标记 unsupportedMode', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [P('CREATE_GAME'), P('    GameEntity EntityID=1'), G('GameType=GT_MERCENARIES')],
    false,
  );
  assert.equal(tracker.gameVM().unsupportedMode, 'mercenaries');
});

/* ====================== 2026-09 扩充计数器（合成夹具；待真机复验） ====================== */

/** 我方 → 对手回合（沿用既有夹具写法） */
function flipToOpp(turn: number): string[] {
  return [
    P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn}`),
  ];
}
function flipToMe(turn: number): string[] {
  return [
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn}`),
  ];
}
/** 从手牌打出（PLAY 块） */
function playFromHand(id: number, cardId: string, player: number, name = 'X'): string[] {
  return [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=${player}] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=${player}] tag=ZONE value=PLAY `,
    ),
    P('BLOCK_END'),
  ];
}
function attackBlock(
  attackerId: number,
  attackerCard: string,
  attackerPlayer: number,
  targetId: number,
  targetCard: string,
  targetPlayer: number,
  inner: string[] = [],
): string[] {
  return [
    P(
      `BLOCK_START BlockType=ATTACK Entity=[entityName=A id=${attackerId} zone=PLAY zonePos=0 cardId=${attackerCard} player=${attackerPlayer}] EffectCardId= EffectIndex=-1 Target=[entityName=T id=${targetId} zone=PLAY zonePos=0 cardId=${targetCard} player=${targetPlayer}] SubOption=-1`,
    ),
    P(`TAG_CHANGE Entity=GameEntity tag=PROPOSED_DEFENDER value=${targetId}`),
    ...inner,
    P('BLOCK_END'),
  ];
}

test('counters(2026-09): 英雄攻击次数双方独立，随从攻击不计；对手打出哮雷龙鹰点亮协同', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...attackBlock(10, 'HERO_08', 1, 11, 'HERO_01', 2),
      ...attackBlock(40, 'CS2_120', 1, 11, 'HERO_01', 2),
      ...flipToOpp(2),
      ...attackBlock(11, 'HERO_01', 2, 10, 'HERO_08', 1),
      ...attackBlock(11, 'HERO_01', 2, 40, 'CS2_120', 1),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.myHeroAttacks, 1);
  assert.equal(c.oppHeroAttacks, 2);
  assert.ok(!c.oppHeroAttacksSynergy);
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=RLK_825',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.oppHeroAttacksSynergy, true, '对手已打出哮雷龙鹰');
  assert.ok(!tracker.countersVM()!.myHeroAttacksSynergy, '我方无卡组不点亮');
});

test('counters(2026-09): 己方回合内英雄受伤只记在该方自己的回合', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 我的回合：我方英雄打随从吃反伤 2；对方英雄同回合受 3 不算对方「己回合受伤」
      ...attackBlock(10, 'HERO_08', 1, 41, 'CS2_121', 2, [
        P('TAG_CHANGE Entity=10 tag=DAMAGE value=2'),
        P('TAG_CHANGE Entity=41 tag=DAMAGE value=1'),
      ]),
      ...attackBlock(40, 'CS2_120', 1, 11, 'HERO_01', 2, [
        P('TAG_CHANGE Entity=11 tag=DAMAGE value=3'),
      ]),
    ],
    false,
  );
  let c = tracker.countersVM()!;
  assert.equal(c.myDamageOnTurn, 2);
  assert.equal(c.oppDamageOnTurn, 0);
  tracker.feedPower(
    [
      ...flipToOpp(2),
      // 对方回合：对方英雄再受 4（累计 7），我方英雄受 5（累计 7）
      ...attackBlock(11, 'HERO_01', 2, 40, 'CS2_120', 1, [
        P('TAG_CHANGE Entity=11 tag=DAMAGE value=7'),
      ]),
      ...attackBlock(41, 'CS2_121', 2, 10, 'HERO_08', 1, [
        P('TAG_CHANGE Entity=10 tag=DAMAGE value=7'),
      ]),
    ],
    false,
  );
  c = tracker.countersVM()!;
  assert.equal(c.oppDamageOnTurn, 4, '对方回合内对方英雄受伤 4');
  assert.equal(c.myDamageOnTurn, 2, '对方回合内我方受伤不计');
});

test('counters(2026-09): 洗入牌库计数（手牌回库 / 直接生成入库），调度换牌不计', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=DECK ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] tag=ZONE value=DECK ',
      ),
      ...fullEntity(60, 'CS2_023', 'DECK', 1, 'SPELL'),
      // FULL_ENTITY 定义块要等下一行才结算
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.myShuffled, 2, '手牌回库 + 生成入库');
  assert.equal(c.oppShuffled, 1);
});

test('counters(2026-09): 地标使用次数按冷却 0→>0 计，冷却递减不计', () => {
  const tracker = makeTracker();
  const loc = (v: number) =>
    P(
      `TAG_CHANGE Entity=[entityName=墓地 id=52 zone=PLAY zonePos=0 cardId=REV_290 player=1] tag=LOCATION_ACTION_COOLDOWN value=${v} `,
    );
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(52, 'REV_290', 'HAND', 1, 'LOCATION'),
      ...playFromHand(52, 'REV_290', 1, '墓地'),
      loc(2),
      loc(1),
      loc(0),
      loc(2),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myLocationsUsed, 2);
  assert.equal(tracker.countersVM()!.oppLocationsUsed, 0);
});

test('counters(2026-09): 发现次数只计来源带 DISCOVER 的 EntityChoices', () => {
  const tracker = makeTracker();
  const choice = (id: number, sourceCard: string, sourceName: string) => [
    L(
      `GameState.DebugPrintEntityChoices() - id=${id} Player=Me#123 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1`,
    ),
    L(
      `GameState.DebugPrintEntityChoices() -   Source=[entityName=${sourceName} id=50 zone=PLAY zonePos=0 cardId=${sourceCard} player=1]`,
    ),
    L(
      'GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=Fireball id=51 zone=SETASIDE zonePos=0 cardId=CS2_029 player=1]',
    ),
    L(`GameState.DebugPrintEntitiesChosen() - id=${id} Player=Me#123 EntitiesCount=1`),
  ];
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...choice(3, 'DS1_184', 'Tracking'),
      ...choice(4, 'CS2_029', 'Fireball'),
      ...choice(5, 'DS1_184', 'Tracking'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myDiscovers, 2, '火球术来源的三选不算发现');
});

test('counters(2026-09): 元素连续回合含本回合，断档归零', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(70, 'WW_025', 'HAND', 1, 'MINION'),
      ...playFromHand(70, 'WW_025', 1),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myElementalStreak, 1, '本回合已打元素');
  tracker.feedPower(flipToOpp(2), false);
  assert.equal(tracker.countersVM()!.myElementalStreak, 1, '已完成 1 回合');
  tracker.feedPower(
    [
      ...flipToMe(3),
      ...fullEntity(71, 'WW_025', 'HAND', 1, 'MINION'),
      ...playFromHand(71, 'WW_025', 1),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myElementalStreak, 2, '1 完成 + 本回合');
  tracker.feedPower([...flipToOpp(4), ...flipToMe(5), ...flipToOpp(6)], false);
  assert.equal(tracker.countersVM()!.myElementalStreak, 0, '第 5 回合没打元素 → 归零');
  assert.equal(tracker.countersVM()!.oppElementalStreak, 0);
});

test('counters(2026-09): 进场按种族/衍生物计数（含召唤），阵亡计数走墓地', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(70, 'TST_DRAGON', 'PLAY', 1, 'MINION'),
      ...fullEntity(71, 'TST_PIRATE', 'PLAY', 2, 'MINION'),
      ...fullEntity(72, 'EX1_158t', 'PLAY', 1, 'MINION'),
      ...fullEntity(73, 'TTN_900t', 'PLAY', 1, 'MINION'),
      ...fullEntity(74, 'REV_845', 'PLAY', 1, 'MINION'),
      ...fullEntity(75, 'SW_075', 'PLAY', 2, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=树人 id=72 zone=PLAY zonePos=1 cardId=EX1_158t player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=骷髅 id=74 zone=PLAY zonePos=1 cardId=REV_845 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=野猪 id=75 zone=PLAY zonePos=1 cardId=SW_075 player=2] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.myDragonsSummoned, 1);
  assert.equal(c.myDragonsPlayed, 0, '无 PLAY 块的召唤不算打出');
  assert.equal(c.oppPiratesSummoned, 1);
  assert.equal(c.myTreants, 1);
  assert.equal(c.myTreantsDead, 1);
  assert.equal(c.myEarthenGolems, 1);
  assert.equal(c.myVolatileSkeletons, 1);
  assert.equal(c.oppElwynnBoars, 1);
  assert.equal(c.myElwynnBoars, 0);
});

test('counters(2026-09): 法术法力取手牌 COST 标签，对手侧回退卡库费用；法术总数双方', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=COST value=2 ',
      ),
      ...playFromHand(20, 'CS2_029', 1, 'Fireball'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_023',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.mySpellMana, 2, '减费后的 COST');
  assert.equal(c.oppSpellMana, 3, '对手按卡库基础费');
  assert.equal(c.mySpellsPlayed, 1);
  assert.equal(c.oppSpellsPlayed, 1);
  assert.equal(c.ceaseless, 2, '双方各打出 1 张');
});

test('counters(2026-09): 他职业牌与连击牌计数；本职业牌不算他职业', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(70, 'CS2_108', 'HAND', 1, 'SPELL'),
      ...playFromHand(70, 'CS2_108', 1),
      ...playFromHand(20, 'CS2_029', 1, 'Fireball'),
      ...fullEntity(71, 'ETC_073', 'HAND', 1, 'MINION'),
      ...playFromHand(71, 'ETC_073', 1),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.myOtherClass, 2, '斩杀（战士）+ 押韵狂人（潜行者）');
  assert.equal(c.myCombo, 1);
  assert.equal(c.oppOtherClass, 0);
});

test('counters(2026-09): 卡组外牌只计生成/获得的手牌，起手牌不计', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      // 起手牌 20 打出：不计
      ...playFromHand(20, 'CS2_029', 1, 'Fireball'),
      // 对局中生成入手再打出：计
      ...fullEntity(60, 'CS2_023', 'HAND', 1, 'SPELL'),
      ...playFromHand(60, 'CS2_023', 1),
      // 对手：从牌库抽到的 31 打出不计（夹具里的起手 30 是合成的 CREATED→HAND，不用它）；
      // 生成入手 61 打出计
      ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_023',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
      ...fullEntity(61, '', 'HAND', 2, 'INVALID'),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=61 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=61 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_029',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  const c = tracker.countersVM()!;
  assert.equal(c.myNotInDeck, 1);
  assert.equal(c.oppNotInDeck, 1);
});

test('counters(2026-09): OVERLOAD_THIS_GAME 玩家标签双方独立', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P('TAG_CHANGE Entity=Me#123 tag=OVERLOAD_THIS_GAME value=3'),
      P('TAG_CHANGE Entity=3 tag=OVERLOAD_THIS_GAME value=2'),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myOverloadGame, 3);
  assert.equal(tracker.countersVM()!.oppOverloadGame, 2);
});

test('counters(2026-09): 圣契减费 = 侍从 1 + 真理追寻者 2 + 旅行者战吼 1 + 旅行者亡语 1；手牌龙数随离手归零', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(70, 'BT_020', 'HAND', 1, 'MINION'),
      ...playFromHand(70, 'BT_020', 1),
      ...fullEntity(71, 'BT_026', 'HAND', 1, 'MINION'),
      ...playFromHand(71, 'BT_026', 1),
      ...fullEntity(72, 'GDB_721', 'HAND', 1, 'MINION'),
      ...playFromHand(72, 'GDB_721', 1),
      ...fullEntity(80, 'TST_DRAGON', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let c = tracker.countersVM()!;
  assert.equal(c.myLibramReduction, 4);
  assert.equal(c.myDragonsInHand, 1);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=W id=72 zone=PLAY zonePos=1 cardId=GDB_721 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...playFromHand(80, 'TST_DRAGON', 1),
    ],
    false,
  );
  c = tracker.countersVM()!;
  assert.equal(c.myLibramReduction, 5, '旅行者亡语 +1');
  assert.equal(c.myDragonsInHand, 0);
  assert.equal(c.oppLibramReduction, 0);
});

test('counters(2026-09): 局外双 0 时 countersVM 仍为 null（空判定覆盖新字段）', () => {
  const tracker = makeTracker();
  assert.equal(tracker.countersVM(), null);
});

test('我方手牌标签仍写入会话，不再上线 DeckVM.hand', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...flipToOpp(2),
      ...flipToMe(3),
      // 对局中由场上河爪豺狼人（id 40）生成入手的奥术智慧
      P('FULL_ENTITY - Creating ID=60 CardID=CS2_023'),
      P('    tag=ZONE value=HAND'),
      P('    tag=CONTROLLER value=1'),
      P('    tag=CARDTYPE value=SPELL'),
      P('    tag=CREATOR value=40'),
      // 起手火球：减费到 2、在手 2 回合、已锻造
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=COST value=2 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=NUM_TURNS_IN_HAND value=2 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=FORGED value=1 ',
      ),
    ],
    false,
  );
  const deck = tracker.deckVM()!;
  assert.equal('hand' in deck, false, 'B16：DeckVM 不再上线我方手牌');
  assert.equal('secrets' in deck, false, 'B16：DeckVM 不再上线我方奥秘');
  const cs = tracker.debugSessions().cs;
  assert.equal(cs.myHand.get(20), 'CS2_029');
  assert.equal(cs.entityCost.get(20), 2);
  assert.equal(cs.turnsInHand.get(20), 2);
  assert.equal(cs.forgedEntities.has(20), true);
  assert.equal(cs.myHandGained.has(20), false, '起手牌不是获得牌');
  assert.equal(cs.myHand.get(60), 'CS2_023');
  assert.equal(cs.myHandGained.has(60), true);
  assert.equal(cs.myHandCreator.get(60), 'CS2_120');
  assert.equal(cs.entityCost.has(60), false, '费用未变不写 entityCost');
});

test('counters(C-03): 额外回合也归档元素连击 / 上一回合法术数，不虚高不少加', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      ...fullEntity(70, 'WW_025', 'HAND', 1, 'MINION'),
      ...playFromHand(70, 'WW_025', 1),
      ...fullEntity(71, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...playFromHand(71, 'CS2_029', 1),
      ...fullEntity(72, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...playFromHand(72, 'CS2_029', 1),
    ],
    false,
  );
  let vm = tracker.countersVM()!;
  assert.equal(vm.myElementalStreak, 1, '本回合已打元素');
  assert.equal(vm.mySpellsThisTurn, 2);
  assert.equal(vm.mySpellsLastTurn, 0);
  // 额外回合：CURRENT_PLAYER 仍是我，TURN 前进，MAIN_START_TRIGGERS 确认
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS'),
    ],
    false,
  );
  vm = tracker.countersVM()!;
  assert.equal(vm.mySpellsLastTurn, 2, '额外回合：上一回合法术数 = 刚结束回合的 2（女王护卫口径）');
  assert.equal(vm.mySpellsThisTurn, 0, '额外回合本回合法术数清零');
  assert.equal(vm.myElementalsLastTurn, 1);
  assert.equal(vm.myElementalsThisTurn, 0);
  assert.equal(vm.myElementalStreak, 1, '已完成 1 回合；额外回合尚未打元素');
  assert.equal(vm.myCardsPlayedThisTurn, 0);
  tracker.feedPower(
    [...fullEntity(73, 'WW_025', 'HAND', 1, 'MINION'), ...playFromHand(73, 'WW_025', 1)],
    false,
  );
  assert.equal(tracker.countersVM()!.myElementalStreak, 2, '1 完成 + 额外回合本回合');
  tracker.feedPower(flipToOpp(3), false);
  assert.equal(tracker.countersVM()!.myElementalStreak, 2, '额外回合也算一个完成回合：连击 2');
  assert.equal(tracker.countersVM()!.mySpellsLastTurn, 0, '额外回合没打法术 → 上一回合 0');
});

test('counters(C-05): 协同点亮按卡组版本记忆化，卡组 / 对手已打出 / 卡库重载都能失效', () => {
  const tracker = makeTracker();
  tracker.feedPower(fixtureHeader(), false);
  const before = tracker.countersVM()!;
  assert.equal(before.myElementalStreakSynergy, false);
  // 导入含艾泽里特巨人（WW_025）的卡组 → 我方协同点亮
  assert.equal(tracker.importDeck(makeCode({ heroes: [7], x1: [90006] })), null);
  const after = tracker.countersVM()!;
  assert.equal(after.myElementalStreakSynergy, true, '卡组变更后重算');
  // 同一版本再取：布尔一致（记忆化命中）
  assert.equal(tracker.countersVM()!.myElementalStreakSynergy, true);
  // 对手打出 WW_025 → 对手协同点亮（签名含已打出 id 集合）
  assert.equal(tracker.countersVM()!.oppElementalStreakSynergy, false);
  tracker.feedPower(
    [...fullEntity(80, 'WW_025', 'HAND', 2, 'MINION'), ...playFromHand(80, 'WW_025', 2)],
    false,
  );
  assert.equal(tracker.countersVM()!.oppElementalStreakSynergy, true);
});
