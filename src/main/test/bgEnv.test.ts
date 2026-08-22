import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { isBgAnomalyCard, isBgTrinketCard, Tracker } from '../tracker';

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
    P('TAG_CHANGE Entity=GameEntity tag=BACON_SUBSET_MURLOC value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=BACON_SUBSET_BEAST value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=BACON_SUBSET_PIRATE value=1'),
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
  assert.equal(isBgAnomalyCard({ type: 'BATTLEGROUND_ANOMALY' }, 'BG27_Anomaly_000'), true);
  assert.equal(isBgAnomalyCard(undefined, 'BG27_Anomaly_000'), true);
  assert.equal(isBgAnomalyCard({ type: 'MINION' }, 'BG27_Anomaly_000'), false);
  assert.equal(isBgTrinketCard({ type: 'BATTLEGROUND_TRINKET' }, 'BG30_MagicItem_301'), true);
  assert.equal(isBgTrinketCard(undefined, 'BG30_MagicItem_301'), true);
  assert.equal(isBgTrinketCard({ type: 'MINION' }, 'BG30_MagicItem_301'), false);
  assert.ok(bg!.anomaly);
  assert.equal(bg!.anomaly!.cardId, 'BG27_Anomaly_000');
  assert.equal(bg!.anomaly!.name, '假异常·金钱大战');

  assert.ok(bg!.myTrinkets);
  assert.equal(bg!.myTrinkets!.length, 2);
  const myIds = bg!.myTrinkets!.map((t) => t.cardId).sort();
  assert.deepEqual(myIds, ['BG30_MagicItem_301', 'BG30_MagicItem_403'].sort());

  assert.ok(bg!.seenRaces);
  assert.deepEqual(bg!.seenRaces, ['BEAST', 'MURLOC']);
  assert.deepEqual(bg!.availableRaces, ['BEAST', 'MURLOC', 'PIRATE']);

  const opp = bg!.heroes.find((h) => h.heroCardId === 'TB_BaconShop_HERO_02');
  assert.ok(opp);
  assert.ok(opp!.trinkets && opp!.trinkets.length >= 1);
  assert.equal(opp!.trinkets![0].cardId, 'BG30_MagicItem_301');
  assert.equal(
    bg!.simUnsupportedReason,
    'trinket',
    '引擎未建模已知饰品时必须隐藏概率而非输出伪精确结果',
  );
});

test('tracker: 对手饰品早于英雄实体时暂存并在注册后触发 fail-close', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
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
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      ...fullEntity(23, 'BG30_MagicItem_301', 'PLAY', 2, 'BATTLEGROUND_TRINKET'),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.equal(
    bg.heroes.find((hero) => hero.heroCardId === 'TB_BaconShop_HERO_02')?.trinkets?.[0]?.cardId,
    'BG30_MagicItem_301',
  );
  assert.equal(bg.simUnsupportedReason, 'trinket');
});

test('tracker: 真英雄先匿名建实体再揭示时仍迁移 Player 等级与饰品', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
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
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=4'),
      ...fullEntity(23, 'BG30_MagicItem_301', 'PLAY', 2, 'BATTLEGROUND_TRINKET'),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, '', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=HERO] id=11 zone=PLAY zonePos=0 cardId= player=2] CardID=TB_BaconShop_HERO_02',
      ),
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.equal(bg.heroes.length, 2, 'Player 占位不得作为第三个空英雄残留');
  const opp = bg.heroes.find((hero) => hero.heroCardId === 'TB_BaconShop_HERO_02');
  assert.equal(opp?.techLevel, 4);
  assert.equal(opp?.trinkets?.[0]?.cardId, 'BG30_MagicItem_301');
  assert.equal(bg.simUnsupportedReason, 'trinket');
});

test('tracker: 本地 Player 占位不阻挡匿名真英雄记录生命与护甲', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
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
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=4'),
      ...fullEntity(10, '', 'PLAY', 1, 'HERO', { HEALTH: 40, ARMOR: 7, DAMAGE: 3 }),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=HERO] id=10 zone=PLAY zonePos=0 cardId= player=1] CardID=TB_BaconShop_HERO_01',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.equal(bg.heroes.length, 1, 'Player 占位必须迁移并删除');
  const mine = bg.heroes.find((hero) => hero.isMine);
  assert.equal(mine?.heroCardId, 'TB_BaconShop_HERO_01');
  assert.equal(mine?.health, 37);
  assert.equal(mine?.armor, 7);
  assert.equal(mine?.techLevel, 4);
});

test('tracker: Season 14 Dark Gift 附魔出现后模拟 fail-close', () => {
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
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      ...fullEntity(
        70,
        '',
        'SETASIDE',
        1,
        'ENCHANTMENT',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=70 zone=SETASIDE zonePos=0 cardId= player=1] CardID=BG36_MidGameEffect_000t16e',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.simUnsupportedReason, 'dark-gift');
});

test('tracker: 36.2 Season 14 build 即使尚未看见附魔也全局 fail-close', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('CREATE_GAME'),
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('BuildNumber=248348'),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.simUnsupportedReason, 'dark-gift');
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
