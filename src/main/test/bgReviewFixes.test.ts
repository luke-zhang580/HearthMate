/**
 * 2026-09-09 审阅台账 B 组修复的 tracker 级回归（B-02 / B-06 / B-07 / B-08 / B-11 / B-12 /
 * B-13 / B-14 / B-15 / B-22 / B-27）。引擎 / IPC 内核级用例见 bgManualSim / bgSimPro 等。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  BG_MINION_COMBAT_SOFT_CAP,
  buildEnchantChildren,
  collectEnchantCardIds,
} from '../trackerBg';
import { bgGameHeader, fullEntity, G, P } from './fixtures/powerLog';
import { cardsDb } from './fixtures/cards';

function makeDb(): CardsDb {
  return cardsDb([
    { id: 'TB_BaconShop_HERO_01', dbfId: 1, name: '我方英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShop_HERO_02', dbfId: 2, name: '对手英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShop_HERO_03', dbfId: 3, name: '对手英雄B', cost: 0, type: 'HERO' },
    { id: 'BG_MY_A', dbfId: 10, name: '我方随从A', cost: 1, type: 'MINION', techLevel: 2 },
    { id: 'BG_MY_B', dbfId: 11, name: '我方随从B', cost: 1, type: 'MINION', techLevel: 1 },
    { id: 'BG_OPP_A', dbfId: 12, name: '对手随从', cost: 1, type: 'MINION', techLevel: 1 },
    { id: 'E80', dbfId: 80, name: '附魔80', cost: 0, type: 'ENCHANTMENT' },
    { id: 'E81', dbfId: 81, name: '附魔81', cost: 0, type: 'ENCHANTMENT' },
    {
      id: 'BGM_HAND',
      dbfId: 90,
      name: '手牌随从',
      cost: 3,
      type: 'MINION',
      attack: 4,
      health: 5,
      techLevel: 2,
    },
    { id: 'BGS_SPELL', dbfId: 91, name: '酒馆法术', cost: 1, type: 'SPELL' },
    { id: 'TB_HeroPower_Mine', dbfId: 92, name: '我方技能', cost: 0, type: 'HERO_POWER' },
    { id: 'TB_HeroPower_Opp', dbfId: 93, name: '对手技能', cost: 0, type: 'HERO_POWER' },
  ]);
}

function bgHead(gameType = 'GT_BATTLEGROUNDS'): string[] {
  return [
    ...bgGameHeader(),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    G(`GameType=${gameType}`),
    G('FormatType=FT_WILD'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
  ];
}

/** 一轮战斗：我方回合结束 → 对手随从入场 → 回到我方回合（提交对手盘面并触发模拟） */
function combatRound(turn: number, myTags: Record<string, number> = {}): string[] {
  return [
    ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4, ...myTags }),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn}`),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ...fullEntity(50 + turn, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ATK: 3, HEALTH: 3 }),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turn + 1}`),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

const tick = () => new Promise<void>((resolve) => setImmediate(resolve));

test('B-22：solo + 白名单异常 + 超级风怒 → 概率隐藏且原因为 mega-windfury', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(19, 'BG27_Anomaly_802', 'SETASIDE', 1, 'BATTLEGROUND_ANOMALY'),
      ...combatRound(5, { MEGA_WINDFURY: 1 }),
    ],
    false,
  );
  await tick();
  const bg = tracker.bgVM()!;
  assert.ok(
    bg.myCombatBoard?.cards.some((c) => c.megaWindfury),
    '夹具确实带超级风怒',
  );
  assert.ok(!bg.simResult, 'basic 不建模异常、pro 不支持超级风怒：不得出任何概率');
  assert.equal(bg.simUnsupportedReason, 'mega-windfury', '概率消失必须有原因');
  assert.equal(tracker.bgOps.bgLiveSimBlockReason(), 'mega-windfury', 'IPC 手动模拟同口径拒绝');
  // 对照：无异常时超级风怒盘面照常出 full basic，无 unsupported 原因
  const plain = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  plain.feedPower([...bgHead(), ...combatRound(5, { MEGA_WINDFURY: 1 })], false);
  await tick();
  assert.ok(plain.bgVM()!.simResult);
  assert.equal(plain.bgVM()!.simUnsupportedReason, undefined);
});

test('B 跨模块 1：mega-windfury 进 BgSession 联合类型，megaWindfuryBlockSeq 变通已删除', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(19, 'BG27_Anomaly_802', 'SETASIDE', 1, 'BATTLEGROUND_ANOMALY'),
      ...combatRound(5, { MEGA_WINDFURY: 1 }),
    ],
    false,
  );
  await tick();
  // 原因走与 trinket / dark-gift / anomaly 同一个字段，不再靠 seq 影子标记
  assert.equal(tracker.bg.bgSimUnsupportedReason, 'mega-windfury');
  // 超级风怒消失后下一轮：refreshBgSim 开头的统一清空让标记自然失效，无需 seq 影子失效
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=我方随从A id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=1] tag=MEGA_WINDFURY value=0 ',
      ),
      ...combatRound(7),
    ],
    false,
  );
  await tick();
  assert.equal(tracker.bg.bgSimUnsupportedReason, undefined);
  assert.notEqual(tracker.bgOps.bgLiveSimBlockReason(), 'mega-windfury');
  const SRC = path.resolve(__dirname, '../../../src');
  const session = fs.readFileSync(path.join(SRC, 'main/gameSession.ts'), 'utf8');
  const bgSrc = fs.readFileSync(path.join(SRC, 'main/trackerBg.ts'), 'utf8');
  assert.match(session, /'trinket' \| 'dark-gift' \| 'anomaly' \| 'mega-windfury' \| undefined/);
  assert.doesNotMatch(bgSrc, /megaWindfuryBlockSeq/);
});

test('B-13：bgLiveSimBlockReason 与 bgVM 同口径（duo / trinket / 非战棋）', () => {
  const duo = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  duo.feedPower(bgHead('GT_BATTLEGROUNDS_DUO'), false);
  assert.equal(duo.bgOps.bgLiveSimBlockReason(), 'duo');
  const trinket = new Tracker(
    cardsDb([
      { id: 'BG30_MagicItem_301', dbfId: 5, name: '饰品', cost: 0, type: 'BATTLEGROUND_TRINKET' },
    ]),
    () => defaultSettings('zh-CN'),
  );
  trinket.feedPower(
    [
      ...bgHead(),
      ...fullEntity(21, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
      // 收尾行：FULL_ENTITY 块要有后续行才会 closePending 并发出 zone 事件
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(trinket.bgOps.bgLiveSimBlockReason(), 'trinket');
  assert.equal(trinket.bgVM()!.simUnsupportedReason, 'trinket');
  const none = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(none.bgOps.bgLiveSimBlockReason(), undefined, '非战棋局不拦');
  const solo = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  solo.feedPower(bgHead(), false);
  assert.equal(solo.bgOps.bgLiveSimBlockReason(), undefined, '普通 solo 局放行');
});

test('B-02 / B-06：手动模拟 extras 按快照补齐且只认英雄一致；手牌只收随从', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(30, 'TB_HeroPower_Mine', 'PLAY', 1, 'HERO_POWER'),
      ...fullEntity(31, 'TB_HeroPower_Opp', 'PLAY', 2, 'HERO_POWER'),
      ...fullEntity(40, 'BGM_HAND', 'HAND', 1, 'MINION'),
      ...fullEntity(41, 'BGS_SPELL', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const mine = tracker.bgOps.bgSimExtrasFor(1, true)!;
  assert.deepEqual(
    mine.hand,
    [{ cardId: 'BGM_HAND', atk: 4, health: 5, techLevel: 2 }],
    'B-06：法术不得以 0/0 随从混入 hand',
  );
  const extras = tracker.bgOps.bgManualSimExtras(undefined, undefined);
  assert.equal(extras.myExtras?.heroPower?.cardId, 'TB_HeroPower_Mine');
  assert.equal(extras.myExtras?.hand?.length, 1, '手动模拟也带手牌');
  assert.equal(extras.oppExtras?.heroPower?.cardId, 'TB_HeroPower_Opp');
  assert.equal(extras.oppExtras?.hand, undefined, '对手手牌不可见');
  const matched = tracker.bgOps.bgManualSimExtras('TB_BaconShop_HERO_01', 'TB_BaconShop_HERO_02');
  assert.ok(matched.myExtras && matched.oppExtras, '英雄与快照一致时两侧都补');
  const foreign = tracker.bgOps.bgManualSimExtras('TB_BaconShop_HERO_99', 'TB_BaconShop_HERO_02');
  assert.equal(foreign.myExtras, undefined, '导入了别人的盘面：我方不补');
  assert.ok(foreign.oppExtras, '对手一致仍补');
  const idle = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.deepEqual(idle.bgOps.bgManualSimExtras(undefined, undefined), {}, '非战棋局无 extras');
});

test('B-07：同 playerId 两条英雄条目时按 bgPlayerHero 权威映射取英雄与 HP', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  // 对手英雄实体被替换（新 HERO 实体到达）：旧条目仍在 heroesBg，映射指向新实体
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(12, 'TB_BaconShop_HERO_03', 'PLAY', 2, 'HERO', { HEALTH: 30, ARMOR: 5 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const byInsertion = [...tracker.bg.heroesBg.values()].find((h) => h.playerId === 2);
  assert.equal(byInsertion?.entityId, 11, '插入序 find 命中的是旧条目（B-07 的病灶）');
  assert.equal(tracker.bgOps.bgHeroEntryForPlayer(2)?.entityId, 12, '权威映射指向当前实体');
  assert.equal(tracker.bgOps.bgHeroForPlayer(2), 'TB_BaconShop_HERO_03');
  tracker.bgOps.noteBgHpCurve();
  assert.equal(tracker.bg.bgHpCurve.at(-1)?.opp, 35, 'HP 曲线取当前英雄 30 + 5 护甲');
  assert.equal(tracker.bg.bgHpCurve.at(-1)?.mine, 40);
});

test('B-08：伤害上限上下文放宽——已知存活 ≥ 5 即可确定，partial 标注下界', () => {
  const heroes = (known: number, dead = 0) => {
    const lines: string[] = [];
    for (let pid = 1; pid <= 8; pid++) {
      const tags: Record<string, number> = {};
      if (pid <= known) tags.HEALTH = 40;
      if (pid <= dead) tags.DAMAGE = 40;
      lines.push(...fullEntity(10 + pid, `TB_BaconShop_HERO_0${pid}`, 'PLAY', pid, 'HERO', tags));
    }
    return lines;
  };
  const make = (known: number, dead = 0) => {
    const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
    tracker.feedPower(
      [
        ...bgGameHeader({ players: 8 }),
        G('GameType=GT_BATTLEGROUNDS'),
        G('PlayerID=1, PlayerName=Me#123'),
        ...heroes(known, dead),
        P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
        P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      ],
      false,
    );
    return tracker;
  };
  const full = make(8).bgOps.bgDamageCapContext();
  assert.deepEqual(full, { currentTurn: 5, numberOfPlayersAlive: 8 }, '8 人全知：精确、无 partial');
  const five = make(5).bgOps.bgDamageCapContext();
  assert.deepEqual(
    five,
    { currentTurn: 5, numberOfPlayersAlive: 5, partial: true },
    '5 人已知存活即可确定上限（真实存活 ≥ 5 时上限只看回合）',
  );
  assert.equal(make(4).bgOps.bgDamageCapContext(), undefined, '已知存活 ≤ 4 且有人未知：无法判定');
  const fourAlive = make(8, 4).bgOps.bgDamageCapContext();
  assert.deepEqual(
    fourAlive,
    { currentTurn: 5, numberOfPlayersAlive: 4 },
    '8 人全知、4 人存活：精确无上限',
  );
  assert.equal(make(5).bgVM()!.simContext?.partial, true, 'UI 拿到 partial 标志');
});

test('B-11：pro 结果回调抛错不再是未处理 rejection，仍落 basic 回退结果', async () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const rejections: unknown[] = [];
  const onRejection = (r: unknown) => rejections.push(r);
  process.on('unhandledRejection', onRejection);
  const warn = console.warn;
  const warned: string[] = [];
  console.warn = (...args: unknown[]) => warned.push(args.map(String).join(' '));
  try {
    tracker.feedPower([...bgHead(), ...combatRound(5)], false);
    let throws = 2;
    tracker.onChange = () => {
      if (throws-- > 0) throw new Error('boom');
    };
    await tick();
    await tick();
    await tick();
    assert.equal(rejections.length, 0, '回调异常必须被 catch');
    assert.ok(
      warned.some((w) => /pro result handling failed/.test(w)),
      '失败路径透出 warn',
    );
    assert.ok(tracker.bg.bgSimResult, '异常后仍有结果（basic 回退）');
  } finally {
    console.warn = warn;
    process.off('unhandledRejection', onRejection);
  }
});

test('B-12：bgVM 不再改写会话状态；深拷贝按源对象身份记忆化', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION'),
      ...fullEntity(21, 'BG_MY_A', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bg.bgTriplesNear.length, 0, '前置：无回合切换时会话里尚未算过三连');
  const vm = tracker.bgVM()!;
  assert.deepEqual(
    vm.triplesNear?.map((t) => t.cardId),
    ['BG_MY_A'],
    '视图纯计算出三连',
  );
  assert.equal(tracker.bg.bgTriplesNear.length, 0, 'bgVM 不得写回会话（去副作用）');

  tracker.feedPower(combatRound(5), false);
  const a = tracker.bgVM()!;
  const b = tracker.bgVM()!;
  assert.ok(a.myCombatBoard && b.myCombatBoard);
  assert.equal(a.myCombatBoard, b.myCombatBoard, '同一快照两次广播复用同一 VM 对象');
  const oppA = a.heroes.find((h) => h.isNextOpponent)!;
  const oppB = b.heroes.find((h) => h.isNextOpponent)!;
  assert.ok(oppA.boards?.length);
  assert.equal(oppA.boards, oppB.boards, 'boards 历史复用');
  assert.notEqual(oppA.boards, tracker.bg.heroesBg.get(11)?.boards, '仍是拷贝而非内部数组');
  tracker.feedPower(combatRound(7), false);
  const c = tracker.bgVM()!;
  assert.notEqual(c.myCombatBoard, a.myCombatBoard, '新战斗 → 新对象');
  assert.equal(c.heroes.find((h) => h.isNextOpponent)!.boards?.length, 2, '历史追加后重建');
  assert.equal(
    tracker.bgVM()!.heroes.find((h) => h.isNextOpponent)!.boards,
    c.heroes.find((h) => h.isNextOpponent)!.boards,
  );
});

test('B-12：随从池 VM 按 bgPoolSeen 修订号记忆化', () => {
  const db = makeDb();
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(bgHead(), false);
  const a = tracker.bgPoolVM();
  assert.equal(tracker.bgPoolVM(), a, '无新随从时复用');
  tracker.feedPower(
    [
      ...fullEntity(60, 'BG_OPP_A', 'PLAY', 2, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  // T-23：池计数挂 BgSession（构筑热路径不再背这两个集合）
  assert.deepEqual([...tracker.bg.bgPoolSeen.entries()], [['BG_OPP_A', 1]], '前置：池计数确实变了');
  const b = tracker.bgPoolVM();
  assert.notEqual(b, a, '池计数变化后重建');
  assert.equal(tracker.bgPoolVM(), b);
});

test('B-14：附魔反向索引增量维护——附着 / 离场 / 换宿主，与全表扫描一致', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(21, 'BG_MY_B', 'PLAY', 1, 'MINION', { ATK: 1, HEALTH: 1 }),
      ...fullEntity(80, 'E80', 'PLAY', 1, 'ENCHANTMENT', { ATTACHED: 20 }),
      ...fullEntity(81, 'E81', 'PLAY', 1, 'ENCHANTMENT', { ATTACHED: 20 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const linear = (eid: number) =>
    collectEnchantCardIds(tracker.cs.enchParent, tracker.cs.enchCards, eid);
  assert.deepEqual(tracker.bgOps.enchantIdsFor(20), ['E80', 'E81']);
  assert.deepEqual(tracker.bgOps.enchantIdsFor(20), linear(20));
  assert.equal(tracker.bgOps.enchantIdsFor(21), undefined);
  // 附魔进墓地 → 摘除
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=ZONE value=GRAVEYARD',
      ),
    ],
    false,
  );
  assert.deepEqual(tracker.bgOps.enchantIdsFor(20), ['E81']);
  assert.deepEqual(tracker.bgOps.enchantIdsFor(20), linear(20));
  // 换宿主：ATTACHED 改值
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=81 zone=PLAY zonePos=0 cardId=E81 player=1] tag=ATTACHED value=21',
      ),
    ],
    false,
  );
  assert.equal(tracker.bgOps.enchantIdsFor(20), undefined);
  assert.deepEqual(tracker.bgOps.enchantIdsFor(21), ['E81']);
  assert.deepEqual(tracker.bgOps.enchantIdsFor(21), linear(21));
  // 快照走同一索引
  tracker.feedPower(combatRound(5), false);
  const mine = tracker.bgVM()!.myCombatBoard!.cards;
  assert.equal(mine.find((c) => c.cardId === 'BG_MY_A')?.enchantCardIds, undefined);
  assert.deepEqual(mine.find((c) => c.cardId === 'BG_MY_B')?.enchantCardIds, ['E81']);
  // 纯函数
  assert.deepEqual(
    [
      ...buildEnchantChildren(
        new Map([
          [1, 9],
          [2, 9],
          [3, 8],
        ]),
      ).entries(),
    ],
    [
      [9, [1, 2]],
      [8, [3]],
    ],
  );
});

test('B-15：bgMinionCombat 在实体进墓地 / 移出游戏时释放；软上限修剪保留活动实体', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(40, 'BGM_HAND', 'HAND', 1, 'MINION', { ATK: 4, HEALTH: 5 }),
      // 商店 / SETASIDE 随从：拿到战斗 tag 但从未进 PLAY
      ...fullEntity(70, 'BG_OPP_A', 'SETASIDE', 1, 'MINION', { ATK: 3, HEALTH: 3 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.ok(tracker.bg.bgMinionCombat.has(70), '前置：SETASIDE 实体也建了条目');
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=70 zone=SETASIDE zonePos=0 cardId=BG_OPP_A player=1] tag=ZONE value=REMOVEDFROMGAME',
      ),
    ],
    false,
  );
  assert.ok(!tracker.bg.bgMinionCombat.has(70), '移出游戏即释放（不要求曾在 PLAY）');
  for (let i = 0; i < BG_MINION_COMBAT_SOFT_CAP + 5; i++) {
    tracker.bg.bgMinionCombat.set(10_000 + i, { atk: 1, health: 1, damage: 0 });
  }
  tracker.bgOps.pruneBgMinionCombat();
  assert.ok(tracker.bg.bgMinionCombat.size < BG_MINION_COMBAT_SOFT_CAP, '超限后修剪');
  assert.ok(tracker.bg.bgMinionCombat.has(20), '我方场上随从保留');
  assert.ok(tracker.bg.bgMinionCombat.has(40), '手牌随从保留（进场时不会重发属性）');
  assert.ok(!tracker.bg.bgMinionCombat.has(10_000), '无归属条目被清');
});

test('B-27：Duo 只在四人组关系齐全时过滤无关 controller，否则保守放行', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(bgHead('GT_BATTLEGROUNDS_DUO'), false);
  assert.equal(tracker.bgOps.bgDuoCombatParticipant(5), true, '队伍未知：放行');
  tracker.bg.bgTeamByPid.set(1, 1);
  tracker.bg.bgTeamByPid.set(3, 1);
  tracker.bg.bgTeamByPid.set(2, 2);
  tracker.bg.bgTeamByPid.set(4, 2);
  assert.equal(tracker.bgOps.bgDuoCombatParticipant(4), true, '对手队友');
  assert.equal(tracker.bgOps.bgDuoCombatParticipant(3), true, '我方队友');
  assert.equal(tracker.bgOps.bgDuoCombatParticipant(5), false, '其它组的 controller 被挡');
  assert.equal(tracker.bgOps.bgDuoCombatParticipant(0), false);
});
