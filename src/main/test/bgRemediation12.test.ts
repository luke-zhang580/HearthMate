/**
 * docs/12 整改 WP-D（酒馆战棋）的行为回归：B1 随从池口径、B2 饰品入引擎、B4 未知量标注、
 * B5 globalInfo / 附魔 scriptData、B7 追赶期跳过模拟、B9 MMR 精确度、B10 trinketsUnknown。
 * 一律走 Tracker 的日志入口做行为断言，不读源码文本。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { setBgEngineCardIds } from '../bgEngineCards';
import { simMinionToBoardEntity } from '../bgSimPro';
import { FULL_BASIC_ITERS } from '../bgSim';
import { parseBgBoardExportDetailed } from '../bgBoardIo';
import { summarizeOutcomeSamples } from '../bgSimSample';
import {
  BG_BOARD_EXPORT_VERSION,
  BG_SIM_ITERS,
  MAX_BG_BOARD_JSON_CHARS,
  bgBoardJsonBoards,
  bgBoardMinionFromJson,
  bgBoardMinionToJson,
} from '../../shared/bgView.js';
import { bgGameHeader, fullEntity, G, P } from './fixtures/powerLog';
import { cardsDb } from './fixtures/cards';

export function makeBgDb(): CardsDb {
  return cardsDb([
    { id: 'TB_BaconShop_HERO_01', dbfId: 1, name: '我方英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShop_HERO_02', dbfId: 2, name: '对手英雄', cost: 0, type: 'HERO' },
    { id: 'TB_BaconShopBob', dbfId: 3, name: '鲍勃', cost: 0, type: 'HERO' },
    {
      id: 'BG_MY_A',
      dbfId: 10,
      name: '我方随从A',
      cost: 1,
      type: 'MINION',
      techLevel: 2,
      races: ['BEAST'],
      bgPool: true,
    },
    {
      id: 'BG_OPP_A',
      dbfId: 12,
      name: '对手随从',
      cost: 1,
      type: 'MINION',
      techLevel: 1,
      races: ['MURLOC'],
      bgPool: true,
    },
    {
      id: 'BG_ELEM',
      dbfId: 13,
      name: '元素随从',
      cost: 2,
      type: 'MINION',
      techLevel: 1,
      races: ['ELEMENTAL'],
      bgPool: true,
    },
    {
      id: 'BG30_MagicItem_301',
      dbfId: 20,
      name: '已建模饰品',
      cost: 0,
      type: 'BATTLEGROUND_TRINKET',
    },
    {
      id: 'BG30_MagicItem_999',
      dbfId: 21,
      name: '未建模饰品',
      cost: 0,
      type: 'BATTLEGROUND_TRINKET',
    },
    { id: 'E80', dbfId: 80, name: '附魔80', cost: 0, type: 'ENCHANTMENT' },
  ]);
}

export function bgHead(gameType = 'GT_BATTLEGROUNDS'): string[] {
  return [
    ...bgGameHeader(),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    G(`GameType=${gameType}`),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
  ];
}

/** 一轮战斗：我方随从入场 → 对手随从入场 → 回合切回（提交盘面并触发模拟） */
export function combatRound(turn: number, myTags: Record<string, number> = {}): string[] {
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

export const tick = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

test('B7：追赶期不跑模拟，结果由追赶结束后的防抖刷新补上', async () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...bgHead(), ...combatRound(5)], true, false);
  assert.equal(
    tracker.bg.bgSimResult,
    null,
    '追赶行重放期间不得产出胜率（历史盘面逐条跑模拟纯属浪费）',
  );

  // 追赶收尾后防抖计时器落地：同一份最终盘面只算一次
  await new Promise<void>((resolve) => setTimeout(resolve, tracker.bgSimDebounceMs + 60));
  await tick();
  assert.ok(tracker.bg.bgSimResult, '追赶结束后必须按最终盘面补一次模拟');

  // 对照：实时行（catchup=false）照旧同步出结果
  const live = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  live.feedPower([...bgHead(), ...combatRound(5)], false);
  assert.ok(live.bg.bgSimResult, '实时行必须立即出结果，B7 不得误伤实时路径');
});

test('B7：追赶期反复喂盘面不会累积在途任务（只留一个防抖槽）', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...bgHead()], true, false);
  for (let turn = 3; turn < 9; turn += 2) {
    tracker.feedPower(combatRound(turn), true, false);
  }
  assert.equal(tracker.bg.bgSimResult, null);
  assert.ok(tracker.bgSimDebounce, '追赶期只保留一个待刷新槽');
});

test('B2：我方饰品进引擎输入，引擎已建模时不再整局 fail-close', () => {
  setBgEngineCardIds(['BG30_MagicItem_301', 'BG_MY_A', 'BG_OPP_A']);
  try {
    const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
    tracker.feedPower(
      [
        ...bgHead(),
        ...fullEntity(70, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
        ...combatRound(5),
      ],
      false,
    );
    const vm = tracker.bgVM()!;
    assert.equal(vm.simUnsupportedReason, undefined, '引擎已实现的饰品不得整局隐藏概率');
    assert.ok(vm.simResult, '饰品赛季必须照常出胜率');
    assert.equal(tracker.bgOps.bgLiveSimBlockReason(), undefined, 'IPC 手动模拟同口径放行');
    const extras = tracker.bgOps.bgSimExtrasFor(1, true);
    assert.deepEqual(
      extras?.trinkets?.map((t) => t.cardId),
      ['BG30_MagicItem_301'],
      '我方饰品必须进 pro 引擎输入',
    );
  } finally {
    setBgEngineCardIds(null);
  }
});

test('B2：引擎未实现的饰品才 fail-close，并在 VM 里点名是哪张', () => {
  setBgEngineCardIds(['BG30_MagicItem_301', 'BG_MY_A', 'BG_OPP_A']);
  try {
    const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
    tracker.feedPower(
      [
        ...bgHead(),
        ...fullEntity(71, 'BG30_MagicItem_999', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
        ...combatRound(5),
      ],
      false,
    );
    const vm = tracker.bgVM()!;
    assert.equal(vm.simUnsupportedReason, 'trinket');
    assert.deepEqual(
      vm.simUnsupportedTrinkets?.map((t) => t.cardId),
      ['BG30_MagicItem_999'],
      '必须告诉用户是哪张饰品导致概率消失',
    );
    assert.equal(vm.simUnsupportedTrinkets?.[0]?.name, '未建模饰品');
  } finally {
    setBgEngineCardIds(null);
  }
});

test('B2：引擎卡表未就绪时按未知处理（fail-close，不得放行）', () => {
  setBgEngineCardIds(null);
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(70, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
      ...combatRound(5),
    ],
    false,
  );
  const vm = tracker.bgVM()!;
  assert.equal(vm.simUnsupportedReason, 'trinket', '卡表未到达前不得假定引擎支持');
  assert.equal(vm.simUnsupportedTrinkets, undefined, '未知不等于「这张不支持」，不得点名');
});

test('B2：Dark Gift 按实体存在性判定，不再按 build 号锁死整个赛季', () => {
  // 旧实现：buildNumber 落在 248348–250000 即整局 fail-close，哪怕一张噩梦礼品都没出现
  const inWindow = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  inWindow.feedPower(
    [P('CREATE_GAME'), P('    GameEntity EntityID=1'), P('        tag=CARDTYPE value=GAME')],
    false,
  );
  inWindow.feedPower([...bgHead(), G('BuildNumber=248900'), ...combatRound(5)].slice(0), false);
  assert.equal(
    inWindow.bgVM()!.simUnsupportedReason,
    undefined,
    'build 号落在旧硬编码窗口内也不得凭空 fail-close',
  );

  const seen = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  seen.feedPower(
    [
      ...bgHead(),
      ...fullEntity(90, 'BG36_MidGameEffect_007e', 'PLAY', 1, 'ENCHANTMENT'),
      ...combatRound(5),
    ],
    false,
  );
  assert.equal(
    seen.bgVM()!.simUnsupportedReason,
    'dark-gift',
    '真出现噩梦礼品附魔时仍必须 fail-close',
  );
});

test('B10：trinketsUnknown 只在对手侧确实有看不见的饰品时才为真', () => {
  setBgEngineCardIds(['BG30_MagicItem_301', 'BG_MY_A', 'BG_OPP_A']);
  try {
    // 本局没有任何饰品：不得再给每条结果都盖「可能有饰品」的戳
    const clean = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
    clean.feedPower([...bgHead(), ...combatRound(5)], false);
    assert.equal(clean.bgVM()!.simResult?.trinketsUnknown, undefined);

    // 我方有饰品 → 说明本局是饰品赛季，对手手上看不见的饰品是真实偏差来源
    const mine = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
    mine.feedPower(
      [
        ...bgHead(),
        ...fullEntity(70, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
        ...combatRound(5),
      ],
      false,
    );
    assert.equal(mine.bgVM()!.simResult?.trinketsUnknown, true);

    // 对手饰品日志可见 → 已进引擎输入，不再标注偏差
    const both = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
    both.feedPower(
      [
        ...bgHead(),
        ...fullEntity(70, 'BG30_MagicItem_301', 'PLAY', 1, 'BATTLEGROUND_TRINKET'),
        ...fullEntity(72, 'BG30_MagicItem_301', 'PLAY', 2, 'BATTLEGROUND_TRINKET'),
        ...combatRound(5),
      ],
      false,
    );
    assert.equal(both.bgVM()!.simResult?.trinketsUnknown, undefined);
  } finally {
    setBgEngineCardIds(null);
  }
});

test('B4：被引擎默认值顶替的输入进 VM 警告表', () => {
  // 对手等级 / 生命 / 英雄齐全 → 只剩结构性未知（对手出牌计数不可见）
  const full = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  full.feedPower([...bgHead(), ...combatRound(5)], false);
  assert.deepEqual(full.bgVM()!.simUnknownInputs, ['oppGlobalInfo']);

  // 对手英雄只有 Player 占位（无 cardId / 无生命 / 无等级）：三项默认值全部上屏
  const blind = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  blind.feedPower(
    [
      ...bgGameHeader(),
      ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
      ...combatRound(5),
    ],
    false,
  );
  const warn = blind.bgVM()!.simUnknownInputs ?? [];
  assert.ok(blind.bgVM()!.simResult, '前置：确实出了结果，警告才有意义');
  for (const key of ['oppTier', 'oppHealth', 'oppHero']) {
    assert.ok(warn.includes(key as never), `未知的 ${key} 必须上屏`);
  }
  assert.equal(warn.includes('myHealth' as never), false, '我方生命已知不得误报');
});

test('B5：我方出牌流水推导 globalInfo；对手侧不猜', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(30, 'BG_ELEM', 'PLAY', 1, 'MINION'),
      ...fullEntity(31, 'BG_MY_A', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const mine = tracker.bgOps.bgSimExtrasFor(1, true);
  assert.equal(mine?.globalInfo?.ElementalsPlayedThisTurn, 1, '元素入场计入本回合');
  assert.equal(mine?.globalInfo?.BeastsSummonedThisGame, 1, 'BG_MY_A 是野兽');
  assert.equal(
    tracker.bgOps.bgSimExtrasFor(2, false)?.globalInfo,
    undefined,
    '对手招募阶段不可见，不得编计数',
  );
});

test('B5：附魔的 TAG_SCRIPT_DATA_NUM_1 与 cardId 逐下标对齐后进引擎', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(80, 'E80', 'PLAY', 1, 'ENCHANTMENT'),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=ATTACHED value=20',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=TAG_SCRIPT_DATA_NUM_1 value=7',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const card = tracker.bgOps.makeBgBoardCard(20, 'BG_MY_A', '我方随从A', 1);
  assert.deepEqual(card.enchantCardIds, ['E80']);
  assert.deepEqual(card.enchantScriptNums, [7], '数值必须跟着附魔一起进盘面卡');
  const sim = tracker.bgOps.cardToSim(card);
  assert.deepEqual(sim.enchantScriptNums, [7]);
  const entity = simMinionToBoardEntity(sim, 1, true);
  assert.deepEqual(entity.enchantments, [{ cardId: 'E80', timing: 1, tagScriptDataNum1: 7 }]);
});

test('B8：悬浮层与主进程共用 v2 盘面格式，附魔与 scriptDataNum 往返不丢', () => {
  const card = {
    cardId: 'BG_MY_A',
    name: '我方随从A',
    cost: 1,
    atk: 5,
    health: 4,
    taunt: true,
    enchantCardIds: ['E80', 'E81'],
    enchantScriptNums: [7, 0],
  };
  const text = JSON.stringify({
    v: BG_BOARD_EXPORT_VERSION,
    mine: [bgBoardMinionToJson(card)],
    opp: [bgBoardMinionToJson({ cardId: 'BG_OPP_A', atk: 3, health: 3 })],
    myHero: 'TB_BaconShop_HERO_01',
    myHealth: 30,
    anomaly: 'BG27_Anomaly_802',
    availableRaces: ['MECH'],
  });

  // 悬浮层侧：结构解析拿回附魔（旧的 v1 解析在这里整块丢掉）
  const shape = bgBoardJsonBoards(text);
  assert.equal(shape.ok, true);
  assert.ok(shape.ok);
  assert.deepEqual(shape.mine[0]?.enchantCardIds, ['E80', 'E81']);
  assert.deepEqual(shape.mine[0]?.enchantScriptNums, [7, 0]);

  // 主进程侧：同一段文本走 bgBoardIo，附魔与 v2 顶层字段一并读出
  const parsed = parseBgBoardExportDetailed(text);
  assert.equal(parsed.ok, true);
  assert.ok(parsed.ok);
  assert.equal(parsed.value.v, BG_BOARD_EXPORT_VERSION);
  assert.deepEqual(parsed.value.mine[0]?.enchantCardIds, ['E80', 'E81']);
  assert.equal(parsed.value.myHealth, 30);
  assert.equal(parsed.value.anomaly, 'BG27_Anomaly_802');
  assert.deepEqual(parsed.value.availableRaces, ['MECH']);

  // 超长文本按「太长」拒绝，不伪装成「不是 JSON」
  const tooLong = `{"mine":[],"opp":[],"pad":"${'x'.repeat(MAX_BG_BOARD_JSON_CHARS)}"}`;
  const rejected = bgBoardJsonBoards(tooLong);
  assert.equal(rejected.ok, false);
  assert.equal(rejected.ok === false && rejected.reason, 'too-long');
});

test('B8：迭代数是单一常量，主进程两个引擎与渲染层标题同源', () => {
  assert.equal(FULL_BASIC_ITERS, BG_SIM_ITERS);
  assert.ok(BG_SIM_ITERS > 0);
});

test('英雄选择：HAND 区的 HERO 候选进 BgVM.heroPicks，选定后清空', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgGameHeader(),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      ...fullEntity(90, 'TB_BaconShop_HERO_01', 'HAND', 1, 'HERO'),
      ...fullEntity(91, 'TB_BaconShop_HERO_02', 'HAND', 1, 'HERO'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .bgVM()
      ?.heroPicks?.map((p) => p.heroCardId)
      .sort(),
    ['TB_BaconShop_HERO_01', 'TB_BaconShop_HERO_02'],
    '选人阶段就要有候选，决策发生在选之前',
  );
  assert.deepEqual(
    tracker.bgVM()?.heroPicks?.map((p) => p.name),
    ['对手英雄', '我方英雄'],
    '候选按名称排序，名字取自卡库',
  );

  // 选定：中选的进 PLAY，其余移出对局 → 候选表清空
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=我方英雄 id=90 zone=HAND zonePos=1 cardId=TB_BaconShop_HERO_01 player=1] tag=ZONE value=PLAY ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=对手英雄 id=91 zone=HAND zonePos=2 cardId=TB_BaconShop_HERO_02 player=1] tag=ZONE value=REMOVEDFROMGAME ',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.heroPicks, undefined, '选定后不该继续挂着候选表');
});

test('英雄选择：对手的 HERO 与局中后期的 HERO 都不算候选', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgGameHeader(),
      G('GameType=GT_BATTLEGROUNDS'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=RivalA#1'),
      ...fullEntity(92, 'TB_BaconShop_HERO_02', 'HAND', 2, 'HERO'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.heroPicks, undefined, '对手手牌里的英雄不是我的候选');

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      ...fullEntity(93, 'TB_BaconShop_HERO_01', 'HAND', 1, 'HERO'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.heroPicks, undefined, '局中过手的 HERO（换皮肤 / 替身）不是候选');
});

test('样本回放：outcomeSamples 压成步骤表，按占比最高的结局取一局', () => {
  const sample = summarizeOutcomeSamples(
    {
      won: [
        {
          actions: [
            { type: 'start-of-combat', playerBoard: [], opponentBoard: [] },
            {
              type: 'attack',
              playerBoard: [{ entityId: 1, cardId: 'BG_MY_A' }],
              opponentBoard: [{ entityId: 2, cardId: 'BG_OPP_A' }],
              sourceEntityId: 1,
              targetEntityId: 2,
              damages: [{ targetEntityId: 2, damage: 5 }],
              deaths: [{ entityId: 2, cardId: 'BG_OPP_A' }],
            },
          ],
        },
      ],
      lost: [{ actions: [] }],
    },
    { won: 80, lost: 20, tied: 0 },
  );
  assert.equal(sample?.outcome, 'won', '取占比最高的结局');
  assert.deepEqual(sample?.steps, [
    { type: 'attack', source: 'BG_MY_A', target: 'BG_OPP_A', damage: 5, deaths: ['BG_OPP_A'] },
  ]);
  assert.equal(
    summarizeOutcomeSamples(undefined, { won: 1, lost: 0, tied: 0 }),
    undefined,
    '没开 includeOutcomeSamples 时不编样本',
  );
});

test('收敛：有效生命只剩一套算法（伤害超过生命时护甲不再冒充剩余血量）', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      // 我方：生命 40 / 伤害 45 / 护甲 3 —— 早已出局，旧的血线算法会记成 3
      P(
        'TAG_CHANGE Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_01 player=1] tag=DAMAGE value=45 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_01 player=1] tag=ARMOR value=3 ',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(
    tracker.bgOps.bgEffectiveHealthForPlayer(1),
    undefined,
    '有效生命 ≤ 0 即视为出局，不返回护甲',
  );
  assert.equal(tracker.bgOps.bgHeroEliminated(tracker.bgOps.bgHeroEntryForPlayer(1)), true);
  tracker.bgOps.noteBgHpCurve();
  assert.equal(tracker.bg.bgHpCurve.at(-1)?.mine, 0, '血线与模拟输入同一算法，不再记成 3');

  const mineVm = tracker.bgVM()!.heroes.find((h) => h.isMine);
  assert.equal(mineVm?.health, 0, '展示用剩余生命不含护甲');
  assert.equal(mineVm?.effectiveHealth, undefined, '已出局不给手动模拟一个正数生命');

  // 对照：还活着时三处一致
  const alive = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  alive.feedPower(
    [
      ...bgHead(),
      P(
        'TAG_CHANGE Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_01 player=1] tag=DAMAGE value=10 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_01 player=1] tag=ARMOR value=3 ',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(alive.bgOps.bgEffectiveHealthForPlayer(1), 33);
  alive.bgOps.noteBgHpCurve();
  assert.equal(alive.bg.bgHpCurve.at(-1)?.mine, 33);
  assert.equal(alive.bgVM()!.heroes.find((h) => h.isMine)?.effectiveHealth, 33);
});

test('收敛：Duo 判定只有一处（bgIsDuo 驱动全部分支）', () => {
  const duo = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  duo.feedPower(bgHead('GT_BATTLEGROUNDS_DUO'), false);
  assert.equal(duo.bgOps.bgIsDuo(), true);
  assert.equal(duo.bgOps.bgLiveSimBlockReason(), 'duo');
  assert.equal(duo.bgPoolVM()?.remainingDoubt, 'duo', '随从池口径同一枚判定');

  const solo = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  solo.feedPower(bgHead(), false);
  assert.equal(solo.bgOps.bgIsDuo(), false);
  assert.equal(solo.bgPoolVM()?.remainingDoubt, undefined);
});

test('WP-D 未完成项 3：TAG_SCRIPT_DATA_NUM_2 一路对齐到引擎 tagScriptDataNum2', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(80, 'E80', 'PLAY', 1, 'ENCHANTMENT'),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=ATTACHED value=20',
      ),
      // 血宝石口径：num1 记攻、num2 记血；只喂 num1 引擎会按 +3/+0 结算
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=TAG_SCRIPT_DATA_NUM_1 value=3',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=TAG_SCRIPT_DATA_NUM_2 value=5',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const card = tracker.bgOps.makeBgBoardCard(20, 'BG_MY_A', '我方随从A', 1);
  assert.deepEqual(card.enchantScriptNums, [3]);
  assert.deepEqual(card.enchantScriptNums2, [5], '第二个数值没跟着附魔进盘面卡');
  const sim = tracker.bgOps.cardToSim(card);
  assert.deepEqual(sim.enchantScriptNums2, [5]);
  assert.deepEqual(simMinionToBoardEntity(sim, 1, true).enchantments, [
    { cardId: 'E80', timing: 1, tagScriptDataNum1: 3, tagScriptDataNum2: 5 },
  ]);
});

test('WP-D 未完成项 3：只有生命加成（num1 缺省）时 num2 照样进引擎', () => {
  const tracker = new Tracker(makeBgDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHead(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
      ...fullEntity(80, 'E80', 'PLAY', 1, 'ENCHANTMENT'),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=ATTACHED value=20',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=附魔80 id=80 zone=PLAY zonePos=0 cardId=E80 player=1] tag=TAG_SCRIPT_DATA_NUM_2 value=4',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const card = tracker.bgOps.makeBgBoardCard(20, 'BG_MY_A', '我方随从A', 1);
  assert.equal(card.enchantScriptNums, undefined, '全 0 的 num1 不传，让引擎走默认');
  assert.deepEqual(card.enchantScriptNums2, [4]);
  const entity = simMinionToBoardEntity(tracker.bgOps.cardToSim(card), 1, true);
  assert.deepEqual(entity.enchantments, [{ cardId: 'E80', timing: 1, tagScriptDataNum2: 4 }]);
});

test('WP-D 未完成项 3：盘面 JSON 往返带上两个 scriptDataNum', () => {
  const json = bgBoardMinionToJson({
    cardId: 'BG_MY_A',
    atk: 5,
    health: 4,
    enchantCardIds: ['E80', 'E81'],
    enchantScriptNums: [3, 0],
    enchantScriptNums2: [5, 1],
  });
  assert.deepEqual(json.enchantScriptNums2, [5, 1]);
  const back = bgBoardMinionFromJson(JSON.parse(JSON.stringify(json)));
  assert.deepEqual(back?.enchantScriptNums2, [5, 1]);
  // 长度对不上整份丢弃：宁可不传也不把甲的加成装到乙头上
  const skewed = bgBoardMinionFromJson({
    cardId: 'BG_MY_A',
    atk: 1,
    health: 1,
    enchantCardIds: ['E80', 'E81'],
    enchantScriptNums2: [5],
  });
  assert.equal(skewed?.enchantScriptNums2, undefined);
});
