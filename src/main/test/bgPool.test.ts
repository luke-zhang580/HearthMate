import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, type CardData } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  BG_POOL_COPIES_BY_TIER,
  BG_POOL_MAX_TIER,
  bgPoolCopiesForTier,
  bgPoolRemaining,
} from '../hs/specialCounters';
import { bgGameHeader, fullEntity, G, gameHeader, P } from './fixtures/powerLog';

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
      ...gameHeader({ zonePlay: false, heroEntity: false }),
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
      ...bgGameHeader({ zonePlay: false }),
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
  assert.equal(
    t1!.minions[0].remaining,
    15,
    'T1 现行 15 份（B-25，Hearthstone Wiki 2026-09-09 核对）',
  );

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
      ...bgGameHeader({ zonePlay: false }),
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
  assert.equal(
    row!.remaining,
    14,
    'T1 现行 15 份（B-25，Hearthstone Wiki 2026-09-09 核对），见过 1 只剩 14',
  );
});

test('tracker: 战棋池份数按酒馆等级（T6=7 / T7=5；表外等级不按 T1 估）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_T6', name: '六级随从', techLevel: 6, races: ['BEAST'], bgPool: true, cost: 6 }),
    card({ id: 'BG_T7', name: '七级随从', techLevel: 7, races: ['BEAST'], bgPool: true, cost: 7 }),
    card({ id: 'BG_T9', name: '表外随从', techLevel: 9, races: ['BEAST'], bgPool: true, cost: 9 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_02', name: '英雄乙', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  bg.feedPower(
    [
      ...bgGameHeader({ zonePlay: false }),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
    ],
    false,
  );
  const vm = bg.bgPoolVM();
  const row = vm?.tiers.find((x) => x.tier === 6)?.minions[0];
  assert.ok(row);
  assert.equal(row!.remaining, 7, 'T6 未见时剩余应为 7 份，不是默认 16');
  assert.equal(row!.seen, undefined);
  const t7 = vm?.tiers.find((x) => x.tier === 7)?.minions[0];
  assert.equal(t7?.remaining, 5, 'T7 = 5 份（B-25），不再回退 T1 口径');
  const t9 = vm?.tiers.find((x) => x.tier === 9)?.minions[0];
  assert.ok(t9, '表外等级仍列出随从');
  assert.equal(t9!.remaining, undefined, '份数未知 → 不显示剩余，而不是拿 T1 份数去减');
});

test('bgPoolCopiesForTier: 表锁 T1–T7 = 15/15/13/11/9/7/5，缺 tier 显式 undefined（B-25）', () => {
  const expected: Record<number, number> = { 1: 15, 2: 15, 3: 13, 4: 11, 5: 9, 6: 7, 7: 5 };
  assert.deepEqual({ ...BG_POOL_COPIES_BY_TIER }, expected);
  assert.equal(BG_POOL_MAX_TIER, 7);
  for (let tier = 1; tier <= BG_POOL_MAX_TIER; tier++) {
    assert.equal(bgPoolCopiesForTier(tier), expected[tier], `T${tier} 必须在表内`);
  }
  assert.equal(bgPoolCopiesForTier(undefined), 15, '无 techLevel → T1 口径（调用方明确无 tier）');
  assert.equal(bgPoolCopiesForTier(Number.NaN), 15);
  assert.equal(bgPoolCopiesForTier(0), undefined, 'T0 不存在');
  assert.equal(bgPoolCopiesForTier(8), undefined, '表外等级不回退 T1');
  assert.equal(bgPoolRemaining(3, undefined), undefined, '份数未知 → 剩余未知');
  assert.equal(bgPoolRemaining(3, 5), 2);
  assert.equal(bgPoolRemaining(9, 5), 0);
});

/**
 * 口径变更（docs/12 B1）：原用例锁的是「本局见过的份数」——任何非 Bob 控制、进 PLAY 的
 * 随从都计一次，故对手战斗盘面上的金卡也要「计满 3 份」。那是按设计就会失真的口径：
 * 对手每场战斗的盘面都是新建实体，同一只随从每交手一次多扣一份，我方卖出又从不回补，
 * 「余 n」只会单调变小。新口径只记**我方当前占用**（进我方 PLAY/HAND 即占用，离场即回补），
 * 因此对手盘面不计、三连自然守恒、卖出自动回补，原来为三连专设的抵扣账本一并删除。
 */
test('B1: 随从池只记我方占用——三连守恒、卖出回补、对手盘面不计', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_M1', name: '淘气的地精', techLevel: 1, races: ['MECH'], bgPool: true, cost: 1 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_02', name: '英雄乙', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  // FULL_ENTITY 定义块要等下一条非缩进行才收口，每批末尾补一条中性行确保 zone 事件已派发
  const flush = P('TAG_CHANGE Entity=GameEntity tag=TURN value=2');
  const row = () => bg.bgPoolVM()?.tiers.find((x) => x.tier === 1)?.minions[0];
  bg.feedPower(
    [
      ...bgGameHeader({ zonePlay: false }),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      // 我方买了 3 张普通「淘气的地精」并逐一上场
      ...fullEntity(40, 'BG_M1', 'PLAY', 1, 'MINION'),
      ...fullEntity(41, 'BG_M1', 'PLAY', 1, 'MINION'),
      ...fullEntity(42, 'BG_M1', 'PLAY', 1, 'MINION'),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 3, '我方场上 3 只各占 1 份');
  assert.equal(row()?.remaining, 12);

  // 三连：3 张普通离场（−3）+ 金卡入场（+3），净占用不变
  bg.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=40 zone=PLAY zonePos=1 cardId=BG_M1 player=1] tag=ZONE value=SETASIDE ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=41 zone=PLAY zonePos=2 cardId=BG_M1 player=1] tag=ZONE value=SETASIDE ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=42 zone=PLAY zonePos=3 cardId=BG_M1 player=1] tag=ZONE value=SETASIDE ',
      ),
      ...fullEntity(50, 'BG_M1_G', 'PLAY', 1, 'MINION'),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 3, '三连金卡占 3 份，组成它的 3 张已释放：净占用仍是 3');
  assert.equal(row()?.remaining, 12);

  // 卖出金卡（招募阶段离场）：3 份全部回补
  bg.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=50 zone=PLAY zonePos=1 cardId=BG_M1_G player=1] tag=ZONE value=GRAVEYARD ',
      ),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, undefined, '卖出后不再占用，不留 0 份残留');
  assert.equal(row()?.remaining, 15);

  // 对手战斗盘面上的金卡：不是我方占用，一份都不计（旧口径在这里计满 3 份）
  bg.feedPower([...fullEntity(60, 'BG_M1_G', 'PLAY', 2, 'MINION'), flush], false);
  assert.equal(row()?.seen, undefined, '对手盘面每场战斗都是新实体，计进来只会越打越离谱');
  assert.equal(row()?.remaining, 15);
});

test('B1: 战斗窗口内的离场是过程态，不回补池份', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_M1', name: '淘气的地精', techLevel: 1, races: ['MECH'], bgPool: true, cost: 1 }),
    card({ id: 'BG_OPP', name: '对手随从', techLevel: 1, races: ['MECH'], bgPool: true, cost: 1 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
    card({ id: 'TB_BaconShop_HERO_02', name: '英雄乙', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  const flush = P('TAG_CHANGE Entity=GameEntity tag=TURN value=2');
  const row = () =>
    bg
      .bgPoolVM()
      ?.tiers.find((x) => x.tier === 1)
      ?.minions.find((m) => m.cardId === 'BG_M1');
  bg.feedPower(
    [
      ...bgGameHeader({ zonePlay: false }),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=Rival#1'),
      ...fullEntity(40, 'BG_M1', 'PLAY', 1, 'MINION'),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 1, '前置：我方场上 1 只占 1 份');
  // 对手随从入场 → 开始收集战斗盘面（FULL_ENTITY 块要等下一批行才收口，故分批喂）
  bg.feedPower(
    [
      ...fullEntity(60, 'BG_OPP', 'PLAY', 2, 'MINION'),
      // FULL_ENTITY 块要等下一条非缩进行才收口；STEP 行不推进回合，不会提前提交盘面
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(bg.bg.bgBoardCollecting, true, '前置：确实进入了战斗收集窗口');
  // 此后我方随从阵亡属于过程态
  bg.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=40 zone=PLAY zonePos=1 cardId=BG_M1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 1, '战斗中阵亡战后会回到场上，回补会让「余 n」每场来回跳');
});

test('B1: 我方手牌里的随从也占池份，打出去不重复计', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_M1', name: '淘气的地精', techLevel: 1, races: ['MECH'], bgPool: true, cost: 1 }),
    card({ id: 'BG_SPELL', name: '酒馆法术', techLevel: 1, bgPool: false, cost: 1 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
  ]);
  const bg = new Tracker(db, () => defaultSettings('zh-CN'));
  const flush = P('TAG_CHANGE Entity=GameEntity tag=TURN value=2');
  const row = () => bg.bgPoolVM()?.tiers.find((x) => x.tier === 1)?.minions[0];
  bg.feedPower(
    [
      ...bgGameHeader({ zonePlay: false }),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      // 买入：进我方手牌即已从池里拿走
      ...fullEntity(40, 'BG_M1', 'HAND', 1, 'MINION'),
      // 酒馆法术同样进手牌，但不占随从池
      ...fullEntity(41, 'BG_SPELL', 'HAND', 1, 'SPELL'),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 1, '买进手牌即占 1 份');
  bg.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=地精 id=40 zone=HAND zonePos=1 cardId=BG_M1 player=1] tag=ZONE value=PLAY ',
      ),
      flush,
    ],
    false,
  );
  assert.equal(row()?.seen, 1, '手牌打到场上是同一实体，不得再计一份');
});

test('B1: 随从池按本局可用部落过滤；Duo 下「余 n」隐藏并给出原因', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    card({ id: 'BG_MECH', name: '机械', techLevel: 1, races: ['MECH'], bgPool: true, cost: 1 }),
    card({ id: 'BG_NAGA', name: '娜迦', techLevel: 1, races: ['NAGA'], bgPool: true, cost: 1 }),
    card({ id: 'BG_NEUTRAL', name: '中立', techLevel: 1, bgPool: true, cost: 1 }),
    card({ id: 'TB_BaconShop_HERO_01', name: '英雄甲', cost: 0 }),
  ]);
  const head = [
    ...bgGameHeader({ zonePlay: false }),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    G('PlayerID=1, PlayerName=Me#123'),
  ];
  const solo = new Tracker(db, () => defaultSettings('zh-CN'));
  solo.feedPower([...head, G('GameType=GT_BATTLEGROUNDS')], false);
  assert.deepEqual(
    solo.bgPoolVM()?.tiers[0]?.minions.map((m) => m.cardId),
    ['BG_MECH', 'BG_NAGA', 'BG_NEUTRAL'],
    '部落未知时不过滤：宁可多列也不要凭空藏起半个池子',
  );

  solo.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=BACON_SUBSET_MECHANICAL value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(
    solo.bgPoolVM()?.tiers[0]?.minions.map((m) => m.cardId),
    ['BG_MECH', 'BG_NEUTRAL'],
    '轮出的部落不再出现在酒馆，不该继续占着列表；中立不受轮换影响',
  );
  assert.equal(solo.bgPoolVM()?.remainingDoubt, undefined);
  assert.equal(solo.bgPoolVM()?.tiers[0]?.minions[0]?.remaining, 15);

  const duo = new Tracker(db, () => defaultSettings('zh-CN'));
  duo.feedPower([...head, G('GameType=GT_BATTLEGROUNDS_DUO')], false);
  const duoPool = duo.bgPoolVM();
  assert.equal(duoPool?.remainingDoubt, 'duo', 'Duo 份数另有一套，必须说明「余 n」不可信');
  assert.equal(
    duoPool?.tiers[0]?.minions[0]?.remaining,
    undefined,
    '不可信时隐藏数字，不能拿单人表去减出一个看着精确的错数',
  );
});
