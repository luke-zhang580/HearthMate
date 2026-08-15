import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { schoolsToList, Tracker } from '../tracker';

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

/** 开局到 MAIN_READY + TURN=1 + 我方当前玩家 */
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
    ...fullEntity(30, '', 'HAND', 2, 'INVALID'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    ...fullEntity(41, 'CS2_121', 'PLAY', 2, 'MINION'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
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
    { id: 'CS2_029', dbfId: 1001, name: '火球术', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
    { id: 'CS2_023', dbfId: 1002, name: '奥术智慧', cost: 3, type: 'SPELL', spellSchool: 'ARCANE' },
    { id: 'CS2_062', dbfId: 1003, name: '地狱烈焰', cost: 4, type: 'SPELL', spellSchool: 'FIRE' },
    { id: 'CS2_120', dbfId: 2001, name: '河爪豺狼人', cost: 2, type: 'MINION' },
    { id: 'CS2_121', dbfId: 2002, name: '霜狼步兵', cost: 2, type: 'MINION' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    { id: 'HERO_01', dbfId: 8, name: 'Garrosh', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
    { id: 'TST_DRAGON', dbfId: 9001, name: '测试龙', cost: 3, type: 'MINION', races: ['DRAGON'] },
    { id: 'ONY_005', dbfId: 71684, name: 'Kazakusan', cost: 8, type: 'MINION' },
    { id: 'CORE_TOY_385', dbfId: 103529, name: 'Timewinder Zarimi', cost: 5, type: 'MINION' },
    { id: 'WW_001', dbfId: 98762, name: 'Kobold Miner', cost: 2, type: 'MINION' },
    { id: 'LOE_111', dbfId: 2999, name: 'Excavated Evil', cost: 5, type: 'SPELL' },
    { id: 'END_005', dbfId: 121060, name: 'Bygone Echoes', cost: 4, type: 'SPELL' },
    { id: 'DED_524', dbfId: 65704, name: 'Multicaster', cost: 4, type: 'MINION' },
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
      P('TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD '),
      P('TAG_CHANGE Entity=[entityName=霜狼步兵 id=41 zone=PLAY zonePos=1 cardId=CS2_121 player=2] tag=ZONE value=GRAVEYARD '),
    ],
    false,
  );
  const c = tracker.countersVM();
  assert.ok(c);
  assert.equal(c!.myMinionsDied, 1);
  assert.equal(c!.oppMinionsDied, 1);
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
      P('TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY '),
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
  assert.deepEqual(schoolsToList(new Map([['FIRE', 1], ['ARCANE', 2]])), [
    { school: 'ARCANE', count: 2 },
    { school: 'FIRE', count: 1 },
  ]);
  assert.deepEqual(schoolsToList(new Map()), []);
  assert.equal(c!.myCardsPlayedThisTurn, 1, 'PLAY 块内打出计入本回合出牌');
});

test('counters: 本回合出牌数在切到对手时清零', () => {
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...fixtureHeader(),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P('TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY '),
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
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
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
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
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
      P('TAG_CHANGE Entity=[entityName=召唤龙 id=60 zone=SETASIDE zonePos=0 cardId=TST_DRAGON player=1] tag=ZONE value=PLAY '),
    ],
    false,
  );
  assert.equal(tracker.countersVM()!.myDragonsPlayed, 0, '召唤 token 不得计入龙打出');
  assert.equal(tracker.countersVM()!.myCardsPlayedThisTurn, 0);

  const blind = makeTracker();
  blind.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CARDTYPE value=PLAYER'),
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

function varint(n: number): number[] {
  const out: number[] = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n) b |= 0x80;
    out.push(b);
  } while (n);
  return out;
}

function makeCode(opts: { heroes: number[]; x1?: number[] }): string {
  const bytes: number[] = [
    0,
    ...varint(1),
    ...varint(2),
    ...varint(opts.heroes.length),
    ...opts.heroes.flatMap(varint),
    ...varint((opts.x1 ?? []).length),
    ...(opts.x1 ?? []).flatMap(varint),
    ...varint(0),
    ...varint(0),
  ];
  return Buffer.from(bytes).toString('base64');
}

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
    [P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '), P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE')],
    false,
  );
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.countersVM()?.myCardsPlayedThisTurn ?? 0, 0);
  assert.equal(tracker.countersVM()?.oppCardsPlayedThisTurn ?? 0, 0);
});
