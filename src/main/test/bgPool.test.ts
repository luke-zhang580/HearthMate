import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, type CardData } from '../cards';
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

function card(partial: Partial<CardData> & Pick<CardData, 'id' | 'name'>): CardData {
  return {
    dbfId: 0,
    cost: 0,
    ...partial,
  };
}

test('cards: bgMinionsByTier groups by techLevel, filters pool, sorts cost then name', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    // 非池内（有 techLevel 也不应收）
    card({ id: 'OUT', name: '局外', techLevel: 1, races: ['BEAST'], bgPool: false, cost: 1 }),
    // 无 bgPool
    card({ id: 'NOP', name: '无标记', techLevel: 2, races: ['MURLOC'], cost: 1 }),
    // tier 2：按 cost→name
    card({ id: 'T2B', name: 'Beta', techLevel: 2, races: ['BEAST'], bgPool: true, cost: 2 }),
    card({ id: 'T2A', name: 'Alpha', techLevel: 2, races: ['DEMON'], bgPool: true, cost: 1 }),
    card({ id: 'T2C', name: 'Charlie', techLevel: 2, races: ['DRAGON'], bgPool: true, cost: 2 }),
    // tier 1
    card({ id: 'T1', name: 'MurlocOne', techLevel: 1, races: ['MURLOC'], bgPool: true, cost: 0 }),
    // 无 techLevel
    card({ id: 'NT', name: 'NoTier', races: ['PIRATE'], bgPool: true, cost: 3 }),
  ]);

  const byTier = db.bgMinionsByTier();
  assert.equal(byTier.has(1), true);
  assert.equal(byTier.has(2), true);
  assert.equal(byTier.has(3), false);
  assert.deepEqual(
    byTier.get(1)!.map((c) => c.id),
    ['T1'],
  );
  // cost 1 的 Alpha 在前；同 cost Beta/Charlie 按 name
  assert.deepEqual(
    byTier.get(2)!.map((c) => c.id),
    ['T2A', 'T2B', 'T2C'],
  );
  // 缓存：再次调用同一引用
  assert.equal(db.bgMinionsByTier(), byTier);
});

test('tracker: bgPoolVM null outside BG; non-empty in GT_BATTLEGROUNDS', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_M1', name: '池随从', techLevel: 1, races: ['BEAST'], bgPool: true, cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_02', name: '英雄乙', cost: 0 }),
  ]);

  // 普通对局
  const ranked = new Tracker(db, () => defaultSettings('zh-CN'));
  ranked.feedPower(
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
      G('GameType=GT_RANKED'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Opp#1'),
    ],
    false,
  );
  assert.equal(ranked.bgPoolVM(), null);

  // 战棋局
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  bg.feedPower(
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
      G('PlayerID=2, PlayerName=Rival#1'),
    ],
    false,
  );
  const pool = bg.bgPoolVM();
  assert.ok(pool);
  assert.ok(pool!.tiers.length >= 1);
  const t1 = pool!.tiers.find((x) => x.tier === 1);
  assert.ok(t1);
  assert.equal(t1!.minions.length, 1);
  assert.equal(t1!.minions[0].cardId, 'BG_M1');
  assert.deepEqual(t1!.minions[0].races, ['BEAST']);
  assert.equal(t1!.minions[0].remaining, 16);

  // memo：输入不变（同一 byTier 缓存）时返回同一 VM 引用（buildState 每拍调用不重建）
  assert.equal(bg.bgPoolVM(), pool, '卡库未重载时应复用同一 VM 对象');

  // 卡库重载（换语言/刷新会走 index()）→ byTier 换新引用 → memo 失效重建且内容正确
  db.loadFromArray([
    card({ id: 'BG_M2', name: '新池随从', techLevel: 2, races: ['MURLOC'], bgPool: true, cost: 1 }),
  ]);
  const pool2 = bg.bgPoolVM();
  assert.ok(pool2);
  assert.notEqual(pool2, pool, '卡库重载后应重建 VM');
  assert.equal(pool2!.tiers.length, 1);
  assert.equal(pool2!.tiers[0].tier, 2);
  assert.equal(pool2!.tiers[0].minions[0].cardId, 'BG_M2');
});

test('tracker: 战棋 PLAY 随从计入池已见并减少估余；Bob 商店不计', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_M1', name: '池随从', techLevel: 1, races: ['BEAST'], bgPool: true, cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShopBob', name: '鲍勃', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  bg.feedPower(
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
      ...fullEntity(11, 'TB_BaconShopBob', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Bob'),
      ...fullEntity(40, 'BG_M1', 'PLAY', 1, 'MINION'),
      ...fullEntity(41, 'BG_M1', 'PLAY', 2, 'MINION'),
    ],
    false,
  );
  const row = bg.bgPoolVM()?.tiers.find((x) => x.tier === 1)?.minions[0];
  assert.ok(row);
  assert.equal(row!.seen, 1, 'Bob 商店那只不计，只计玩家 1 的 PLAY');
  assert.equal(row!.remaining, 15);
});

test('tracker: 战棋池份数按酒馆等级（T6=7）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_T6', name: '六级随从', techLevel: 6, races: ['BEAST'], bgPool: true, cost: 6 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_02', name: '英雄乙', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  bg.feedPower(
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
      G('PlayerID=2, PlayerName=Rival#1'),
    ],
    false,
  );
  const row = bg.bgPoolVM()?.tiers.find((x) => x.tier === 6)?.minions[0];
  assert.ok(row);
  assert.equal(row!.remaining, 7, 'T6 未见时剩余应为 7 份，不是默认 16');
  assert.equal(row!.seen, undefined);
});
