/**
 * docs/12 整改 WP-D（酒馆战棋）的行为回归。一律走 Tracker 的日志入口做行为断言，不读源码文本。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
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
