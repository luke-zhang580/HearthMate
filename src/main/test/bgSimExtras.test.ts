import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { buildBattleInfo, type SimSideExtras } from '../bgSimPro';
import type { SimMinion } from '../bgSim';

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

function bgGameHead(): string[] {
  return [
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
    G('PlayerID=2, PlayerName=RivalA#1'),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
  ];
}

const M = (cardId: string, atk: number, health: number): SimMinion => ({ cardId, atk, health });

test('buildBattleInfo：extras 缺省时输入与旧版完全一致（fail-safe 基线）', () => {
  const info = buildBattleInfo([M('a', 1, 1)], [M('b', 2, 2)], {}, 100);
  const p = info.playerBoard.player;
  assert.equal(p.heroPowerId, undefined);
  assert.deepEqual(p.heroPowers, []);
  assert.equal(p.questRewards, undefined);
  assert.equal(p.hand, undefined);
  assert.deepEqual(p.globalInfo, {});
  assert.equal(info.opponentBoard.player.heroPowerId, undefined);
});

test('buildBattleInfo：英雄技能/任务奖励/手牌/血宝石按侧落位，实体 id 不与盘面冲突', () => {
  const myExtras: SimSideExtras = {
    heroPower: { cardId: 'HP_MINE', used: true },
    questRewards: ['QR_1', 'QR_2'],
    hand: [M('HAND_1', 2, 3)],
    bloodGem: { atk: 2, health: 1 },
  };
  const oppExtras: SimSideExtras = { heroPower: { cardId: 'HP_OPP', used: false } };
  const info = buildBattleInfo([M('a', 1, 1)], [M('b', 2, 2)], { myExtras, oppExtras }, 100);
  const mine = info.playerBoard.player;
  assert.equal(mine.heroPowerId, 'HP_MINE');
  assert.equal(mine.heroPowers.length, 1);
  assert.equal(mine.heroPowers[0].cardId, 'HP_MINE');
  assert.equal(mine.heroPowers[0].used, true);
  assert.deepEqual(mine.questRewards, ['QR_1', 'QR_2']);
  assert.equal(mine.hand?.length, 1);
  assert.equal(mine.hand![0].cardId, 'HAND_1');
  assert.equal(mine.hand![0].friendly, true);
  assert.equal(mine.globalInfo?.BloodGemAttackBonus, 2);
  assert.equal(mine.globalInfo?.BloodGemHealthBonus, 1);
  const opp = info.opponentBoard.player;
  assert.equal(opp.heroPowerId, 'HP_OPP');
  assert.equal(opp.heroPowers[0].used, false);
  assert.equal(opp.questRewards, undefined);
  // 实体 id 全局唯一：盘面 + 手牌 + 技能实体互不重复
  const ids = [
    ...info.playerBoard.board.map((e) => e.entityId),
    ...info.opponentBoard.board.map((e) => e.entityId),
    ...(mine.hand ?? []).map((e) => e.entityId),
    mine.heroPowers[0].entityId,
    opp.heroPowers[0].entityId,
  ];
  assert.equal(new Set(ids).size, ids.length);
});

test('buildBattleInfo：Duo 空主盘提升队友时 extras 随所属玩家一起换位', () => {
  const myExtras: SimSideExtras = { heroPower: { cardId: 'HP_ME', used: false } };
  const mateExtras: SimSideExtras = { heroPower: { cardId: 'HP_MATE', used: false } };
  const info = buildBattleInfo(
    [], // 我方主盘空 → 队友提升
    [M('b', 2, 2)],
    {
      myExtras,
      myTeammate: { board: [M('mate', 3, 3)], hero: 'MATE_HERO', extras: mateExtras },
    },
    100,
  );
  assert.equal(info.playerBoard.player.heroPowerId, 'HP_MATE');
  assert.equal(info.playerTeammateBoard?.player.heroPowerId, 'HP_ME');
});

test('tracker: 战棋 HERO_POWER / BATTLEGROUND_QUEST_REWARD 从日志登记并透出 bgVM，离场清理', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgGameHead(),
      ...fullEntity(20, 'TB_HeroPower_Mine', 'PLAY', 1, 'HERO_POWER'),
      ...fullEntity(21, 'TB_HeroPower_Opp', 'PLAY', 2, 'HERO_POWER'),
      ...fullEntity(30, 'BG24_Quest_Reward', 'PLAY', 1, 'BATTLEGROUND_QUEST_REWARD'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(tracker.bg.bgHeroPowerByPid.get(1), {
    cardId: 'TB_HeroPower_Mine',
    entityId: 20,
  });
  assert.deepEqual(tracker.bg.bgHeroPowerByPid.get(2), {
    cardId: 'TB_HeroPower_Opp',
    entityId: 21,
  });
  const heroes = tracker.bgVM()!.heroes;
  const mine = heroes.find((h) => h.isMine)!;
  assert.equal(mine.heroPowerCardId, 'TB_HeroPower_Mine');
  assert.deepEqual(mine.questRewards, ['BG24_Quest_Reward']);
  const opp = heroes.find((h) => !h.isMine)!;
  assert.equal(opp.heroPowerCardId, 'TB_HeroPower_Opp');
  assert.equal(opp.questRewards, undefined);

  // 任务奖励离场即清理；英雄技能换新（如英雄变身）时新实体覆盖旧实体
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=30 zone=PLAY zonePos=0 cardId=BG24_Quest_Reward player=1] tag=ZONE value=GRAVEYARD',
      ),
      ...fullEntity(22, 'TB_HeroPower_Mine2', 'PLAY', 1, 'HERO_POWER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.bgOps.bgQuestRewardsForPid(1).length, 0);
  assert.deepEqual(tracker.bg.bgHeroPowerByPid.get(1), {
    cardId: 'TB_HeroPower_Mine2',
    entityId: 22,
  });
});

test('tracker: bgSimExtrasFor 组装英雄技能与手牌（卡库基础身材），缺数据返回 undefined', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'BGM_HAND',
      dbfId: 70001,
      name: '手牌随从',
      cost: 3,
      type: 'MINION',
      collectible: false,
      attack: 4,
      health: 5,
      techLevel: 2,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgGameHead(),
      ...fullEntity(20, 'TB_HeroPower_Mine', 'PLAY', 1, 'HERO_POWER'),
      ...fullEntity(40, 'BGM_HAND', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const mine = tracker.bgOps.bgSimExtrasFor(1, true)!;
  assert.equal(mine.heroPower?.cardId, 'TB_HeroPower_Mine');
  assert.equal(mine.heroPower?.used, false);
  // used=「本回合已用」：只认 HERO_POWER 实体的 EXHAUSTED 镜像。
  // 本局累计次数（NUM_TIMES_HERO_POWER_USED_THIS_GAME）>0 不得置 used——
  // 引擎战斗内会消费 used，累计语义会让效果每场凭空触发。
  tracker.feedPower(
    [P('TAG_CHANGE Entity=2 tag=NUM_TIMES_HERO_POWER_USED_THIS_GAME value=3')],
    false,
  );
  assert.equal(tracker.bgOps.bgSimExtrasFor(1, true)!.heroPower?.used, false);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=20 zone=PLAY zonePos=0 cardId=TB_HeroPower_Mine player=1] tag=EXHAUSTED value=1',
      ),
    ],
    false,
  );
  assert.equal(tracker.bgOps.bgSimExtrasFor(1, true)!.heroPower?.used, true);
  // 游戏回合开始把 EXHAUSTED 复位为 0 → 镜像自动跟随
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN id=20 zone=PLAY zonePos=0 cardId=TB_HeroPower_Mine player=1] tag=EXHAUSTED value=0',
      ),
    ],
    false,
  );
  assert.equal(tracker.bgOps.bgSimExtrasFor(1, true)!.heroPower?.used, false);
  assert.equal(mine.hand?.length, 1);
  assert.deepEqual(mine.hand![0], { cardId: 'BGM_HAND', atk: 4, health: 5, techLevel: 2 });
  // withHand=false（对手/队友）不带手牌
  const noHand = tracker.bgOps.bgSimExtrasFor(1, false)!;
  assert.equal(noHand.hand, undefined);
  // 无任何可用数据的 pid → undefined（保持旧输入）
  assert.equal(tracker.bgOps.bgSimExtrasFor(7, true), undefined);
});
