import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { PowerLogParser, PowerEvent } from '../hs/powerLog';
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

/** 合成酒馆战棋对局片段：多英雄 + 血/甲/等级/名次 + 对手随从入场 */
function bgFixtureLines(): string[] {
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
    P('    Player EntityID=4 PlayerID=3 GameAccountId=[hi=1 lo=4]'),
    P('        tag=CONTROLLER value=3'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=3'),
    // 三名战棋英雄
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', {
      HEALTH: 40,
      ARMOR: 5,
      DAMAGE: 0,
    }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 10,
    }),
    ...fullEntity(12, 'BG21_HERO_000', 'PLAY', 3, 'HERO', {
      HEALTH: 40,
      ARMOR: 2,
      DAMAGE: 0,
    }),
    G('BuildNumber=244584'),
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=3459'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    G('PlayerID=3, PlayerName=RivalB#2'),
    // 玩家实体上的等级 / 名次 / 下个对手
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P('TAG_CHANGE Entity=2 tag=PLAYER_LEADERBOARD_PLACE value=2 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_LEADERBOARD_PLACE value=1 '),
    P('TAG_CHANGE Entity=4 tag=PLAYER_TECH_LEVEL value=4 '),
    P('TAG_CHANGE Entity=4 tag=PLAYER_LEADERBOARD_PLACE value=3 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
    // 英雄受伤
    P('TAG_CHANGE Entity=11 tag=DAMAGE value=15 '),
    P('TAG_CHANGE Entity=11 tag=ARMOR value=3 '),
    // 我方回合结束 → 对战；对手随从成批入场
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ...fullEntity(50, 'BG22_401', 'PLAY', 2, 'MINION'),
    ...fullEntity(51, 'BGS_017', 'PLAY', 2, 'MINION'),
    // 关闭最后一个 FULL_ENTITY 的 pending，否则 CREATED→PLAY 不会发出
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
}

test('parser: emits BG entityTag whitelist (hero HP/armor + player place/tier)', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of bgFixtureLines()) parser.handleLine(line);

  const tags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  const by = (tag: string, entityId?: number) =>
    tags.filter((e) => e.tag === tag && (entityId == null || e.entityId === entityId));

  assert.ok(by('HEALTH', 10).length >= 1);
  assert.equal(by('HEALTH', 10)[0].value, 40);
  assert.ok(by('ARMOR', 10).some((e) => e.value === 5));
  assert.ok(by('PLAYER_TECH_LEVEL').some((e) => e.value === 3));
  assert.ok(by('PLAYER_LEADERBOARD_PLACE').some((e) => e.value === 1));
  assert.ok(by('NEXT_OPPONENT_PLAYER_ID').some((e) => e.value === 2));
  // 战棋模式下随从战斗属性应发出（战斗快照需要）
  const minionHp: string[] = [
    P('FULL_ENTITY - Creating ID=99 CardID=BG22_401'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=HEALTH value=7'),
    P('    tag=ATK value=3'),
    P('    tag=TAUNT value=1'),
    // closePending 才发出战斗 tag；与真实日志 FULL_ENTITY 块结束后的 STEP 对齐
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
  const before = tags.length;
  for (const line of minionHp) parser.handleLine(line);
  const afterTags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  assert.ok(afterTags.length > before, 'BG MINION HEALTH should emit entityTag');
  assert.ok(afterTags.some((e) => e.entityId === 99 && e.tag === 'HEALTH' && e.value === 7));
  assert.ok(afterTags.some((e) => e.entityId === 99 && e.tag === 'ATK' && e.value === 3));
  assert.ok(afterTags.some((e) => e.entityId === 99 && e.tag === 'TAUNT' && e.value === 1));
});

test('parser: GT_BATTLEGROUNDS_DUO emits MINION combat entityTags (incl. CLEAVE/MEGA_WINDFURY)', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    G('GameType=GT_BATTLEGROUNDS_DUO'),
    P('FULL_ENTITY - Creating ID=99 CardID=BG22_401'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=HEALTH value=7'),
    P('    tag=ATK value=3'),
    P('    tag=CLEAVE value=1'),
    P('    tag=MEGA_WINDFURY value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ]) {
    parser.handleLine(line);
  }
  const tags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  assert.ok(
    tags.some((e) => e.entityId === 99 && e.tag === 'HEALTH' && e.value === 7),
    'Duo 下随从 HEALTH 应发出',
  );
  assert.ok(tags.some((e) => e.entityId === 99 && e.tag === 'ATK' && e.value === 3));
  assert.ok(tags.some((e) => e.entityId === 99 && e.tag === 'CLEAVE' && e.value === 1));
  assert.ok(tags.some((e) => e.entityId === 99 && e.tag === 'MEGA_WINDFURY' && e.value === 1));
});

test('tracker: Duo gameType 开启 bgMode（bgVM 非空、英雄可注册）', () => {
  const db = new CardsDb(os.tmpdir());
  for (const gt of [
    'GT_BATTLEGROUNDS_DUO',
    'GT_BATTLEGROUNDS_DUO_FRIENDLY',
    'GT_BATTLEGROUNDS_DUO_VS_AI',
    'GT_BATTLEGROUNDS_AI',
  ]) {
    const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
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
        G(`GameType=${gt}`),
        G('PlayerID=1, PlayerName=Me#123'),
        G('PlayerID=2, PlayerName=RivalA#1'),
        ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
        ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
        P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      ],
      false,
    );
    const bg = tracker.bgVM();
    assert.ok(bg, `${gt} 应开启 bgMode`);
    assert.ok(bg!.heroes.length >= 2, `${gt} 下英雄应注册进 bgVM`);
    assert.equal(
      bg!.simUnsupportedReason,
      gt.includes('BATTLEGROUNDS_DUO') ? 'duo' : undefined,
      '四盘接力尚未建模时 Duo 必须禁用 1v1 概率',
    );
  }
});

test('tracker: BG 阵容优先信 CARDTYPE，不把含 _HERO_ 的随从当英雄或未知法术当随从', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgFixtureLines(),
      ...fullEntity(90, 'BG22_HERO_305t', 'PLAY', 2, 'MINION', { ATK: 3, HEALTH: 3 }),
      ...fullEntity(91, 'BG_UNKNOWN_SPELL', 'PLAY', 2, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(!bg!.heroes.some((h) => h.heroCardId === 'BG22_HERO_305t'));
  const opp = bg!.heroes.find((h) => h.isNextOpponent)?.lastBoard ?? [];
  assert.ok(opp.some((c) => c.cardId === 'BG22_HERO_305t'));
  assert.ok(!opp.some((c) => c.cardId === 'BG_UNKNOWN_SPELL'));
});

test('tracker: 上次战斗对手归属不随 NEXT_OPPONENT 切换', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [...bgFixtureLines(), P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=3 ')],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.equal(bg.heroes.find((h) => h.isLastCombatOpponent)?.heroCardId, 'TB_BaconShop_HERO_02');
  assert.equal(bg.heroes.find((h) => h.isNextOpponent)?.heroCardId, 'BG21_HERO_000');
});

/** 战棋 Duo：两队各二人（pid 1+2 同队 vs pid 3+4），可选 NEXT_OPPONENT=3 */
function bgDuoFixture(withNextOpp = true): string[] {
  const lines = [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=1'),
    P('        tag=TEAM_ID value=1'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=2'),
    P('        tag=TEAM_ID value=1'),
    P('    Player EntityID=4 PlayerID=3 GameAccountId=[hi=1 lo=4]'),
    P('        tag=CONTROLLER value=3'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=3'),
    P('        tag=TEAM_ID value=2'),
    P('    Player EntityID=5 PlayerID=4 GameAccountId=[hi=1 lo=5]'),
    P('        tag=CONTROLLER value=4'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=PLAYER_ID value=4'),
    P('        tag=TEAM_ID value=2'),
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    ...fullEntity(12, 'TB_BaconShop_HERO_03', 'PLAY', 3, 'HERO', { HEALTH: 40 }),
    ...fullEntity(13, 'TB_BaconShop_HERO_04', 'PLAY', 4, 'HERO', { HEALTH: 40 }),
    G('GameType=GT_BATTLEGROUNDS_DUO'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=Mate#77'),
    G('PlayerID=3, PlayerName=EnemyA#1'),
    G('PlayerID=4, PlayerName=EnemyB#2'),
  ];
  if (withNextOpp) lines.push(P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=3 '));
  return lines;
}

test('Duo：队友随从不进对手阵容；oppName 不落到队友；战棋 turns 记商店回合', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: Record<string, unknown>[] = [];
  tracker.onMatch = (m) => recorded.push(m as unknown as Record<string, unknown>);

  tracker.feedPower(
    [
      ...bgDuoFixture(),
      // 招募期我方随从
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 战斗开始
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=1'),
      // 队友随从（controller=2）与对手随从（controller=3）都入场
      ...fullEntity(50, 'BG_MATE_X', 'PLAY', 2, 'MINION'),
      ...fullEntity(60, 'BG_ENEMY_A', 'PLAY', 3, 'MINION'),
      ...fullEntity(61, 'BG_ENEMY_B', 'PLAY', 3, 'MINION'),
      ...fullEntity(62, 'BG_ENEMY_MATE', 'PLAY', 4, 'MINION'),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=A id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_A player=3] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=1] SubOption=-1',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      // 战斗结束回到我方回合 → commit
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=10'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      // 结束
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );

  const bg = tracker.bgVM();
  assert.ok(bg);
  const allBoards = bg!.heroes.flatMap((h) => [
    ...(h.lastBoard ?? []),
    ...(h.boards ?? []).flatMap((b) => b.cards),
  ]);
  assert.ok(
    allBoards.some((c) => c.cardId.startsWith('BG_ENEMY')),
    '对手随从应进入阵容',
  );
  assert.ok(!allBoards.some((c) => c.cardId === 'BG_MATE_X'), '队友随从不得混入对手阵容');
  assert.deepEqual(
    bg!.duoBoards?.myTeammate?.board.cards.map((card) => card.cardId),
    ['BG_MATE_X'],
  );
  assert.deepEqual(
    bg!.duoBoards?.oppTeammate?.board.cards.map((card) => card.cardId),
    ['BG_ENEMY_MATE'],
  );
  assert.equal(bg!.simUnsupportedReason, undefined, '四盘均观测后允许 Firestone Duo 模拟');

  assert.equal(recorded.length, 1);
  assert.notEqual(recorded[0].oppName, 'Mate#77', 'oppName 不是队友');
  // 战棋 TURN 含战斗回合：战绩记商店回合数 ceil(10/2)=5
  assert.equal(recorded[0].turns, 5);
});

test('Duo：已知四人组中的存活空盘仍视为完整四盘输入', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgDuoFixture(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=1'),
      // pid2（我方队友）和 pid3（交手对手）均为空；仅对方队友有随从。
      ...fullEntity(62, 'BG_ENEMY_MATE', 'PLAY', 4, 'MINION', { ATK: 1, HEALTH: 1 }),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=Mate id=62 zone=PLAY zonePos=1 cardId=BG_ENEMY_MATE player=4] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=1] SubOption=-1',
      ),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.deepEqual(bg.duoBoards?.myTeammate?.board.cards, []);
  assert.deepEqual(
    bg.duoBoards?.oppTeammate?.board.cards.map((card) => card.cardId),
    ['BG_ENEMY_MATE'],
  );
  assert.equal(bg.simUnsupportedReason, undefined);
});

test('Duo：TEAM_ID 晚于首攻冻结盘到达时立即重建四盘输入', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgDuoFixture().filter((line) => !line.includes('tag=TEAM_ID')),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=1'),
      // pid2 队友存活但空盘；冻结时 TEAM_ID 未到，不能依靠既有 board map 补齐。
      ...fullEntity(60, 'BG_ENEMY_A', 'PLAY', 3, 'MINION', { ATK: 1, HEALTH: 1 }),
      ...fullEntity(62, 'BG_ENEMY_MATE', 'PLAY', 4, 'MINION', { ATK: 1, HEALTH: 1 }),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=Enemy id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_A player=3] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=1] SubOption=-1',
      ),
    ],
    false,
  );
  assert.equal(tracker.bgVM()!.simUnsupportedReason, 'duo');
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=2 tag=TEAM_ID value=1'),
      P('TAG_CHANGE Entity=3 tag=TEAM_ID value=1'),
      P('TAG_CHANGE Entity=4 tag=TEAM_ID value=2'),
      P('TAG_CHANGE Entity=5 tag=TEAM_ID value=2'),
    ],
    false,
  );
  assert.equal(
    tracker.debugSessions().bg.bgDuoDataReady,
    true,
    '晚到队伍关系应同步消费既有冻结盘，不等待下一场战斗',
  );
  assert.deepEqual(tracker.bgVM()!.duoBoards?.myTeammate?.board.cards, []);
  assert.equal(tracker.bgVM()!.simUnsupportedReason, undefined);
});

test('Duo：首攻前我方随从换控到队友后进入队友盘', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgDuoFixture(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(60, 'BG_ENEMY_A', 'PLAY', 3, 'MINION', { ATK: 1, HEALTH: 1 }),
      ...fullEntity(62, 'BG_ENEMY_MATE', 'PLAY', 4, 'MINION', { ATK: 1, HEALTH: 1 }),
      P('TAG_CHANGE Entity=20 tag=CONTROLLER value=2'),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=Enemy id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_A player=3] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=2] SubOption=-1',
      ),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.ok(!bg.myCombatBoard?.cards.some((card) => card.cardId === 'BG_MY_A'));
  assert.ok(bg.duoBoards?.myTeammate?.board.cards.some((card) => card.cardId === 'BG_MY_A'));
});

test('Duo：首攻前 CHANGE_ENTITY 同步刷新交手双方与两名队友四盘', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgDuoFixture(),
      ...fullEntity(20, 'BG_MY_OLD', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=9'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=EnemyA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(50, 'BG_MATE_OLD', 'PLAY', 2, 'MINION', { ATK: 1, HEALTH: 1 }),
      ...fullEntity(60, 'BG_ENEMY_OLD', 'PLAY', 3, 'MINION', { ATK: 1, HEALTH: 1 }),
      ...fullEntity(62, 'BG_ENEMY_MATE_OLD', 'PLAY', 4, 'MINION', { ATK: 1, HEALTH: 1 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=Mate id=50 zone=PLAY zonePos=1 cardId=BG_MATE_OLD player=2] CardID=BG_MATE_NEW',
      ),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=Enemy id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_OLD player=3] CardID=BG_ENEMY_NEW',
      ),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=EnemyMate id=62 zone=PLAY zonePos=1 cardId=BG_ENEMY_MATE_OLD player=4] CardID=BG_ENEMY_MATE_NEW',
      ),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=Enemy id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_NEW player=3] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_OLD player=1] SubOption=-1',
      ),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=Mate id=50 zone=PLAY zonePos=1 cardId=BG_MATE_NEW player=2] CardID=BG_MATE_AFTER_FREEZE',
      ),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=Enemy id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_NEW player=3] CardID=BG_ENEMY_AFTER_FREEZE',
      ),
      P('TAG_CHANGE Entity=60 tag=ATK value=99'),
    ],
    false,
  );

  const bg = tracker.bgVM()!;
  assert.deepEqual(
    bg.duoBoards?.myTeammate?.board.cards.map((card) => card.cardId),
    ['BG_MATE_NEW'],
  );
  assert.deepEqual(
    bg.duoBoards?.oppTeammate?.board.cards.map((card) => card.cardId),
    ['BG_ENEMY_MATE_NEW'],
  );
  assert.ok(
    bg.heroes
      .find((hero) => hero.isLastCombatOpponent)
      ?.lastBoard?.some((card) => card.cardId === 'BG_ENEMY_NEW'),
  );
  assert.ok(
    !bg.heroes
      .find((hero) => hero.isLastCombatOpponent)
      ?.lastBoard?.some((card) => card.cardId === 'BG_ENEMY_AFTER_FREEZE' || card.atk === 99),
  );
});

test('Solo：我方随从首攻前换控后即使没有 ATTACK 也同步双方快照', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgFixtureLines(),
      ...fullEntity(20, 'BG_STOLEN', 'PLAY', 1, 'MINION', { ATK: 3, HEALTH: 3 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const internal = tracker as unknown as {
    snapshotMyCombatBoard(): void;
    commitBgBoardSnap(): void;
  };
  internal.snapshotMyCombatBoard();
  assert.ok(tracker.bgVM()!.myCombatBoard?.cards.some((card) => card.cardId === 'BG_STOLEN'));
  tracker.feedPower([P('TAG_CHANGE Entity=20 tag=CONTROLLER value=2')], false);
  internal.commitBgBoardSnap();

  const bg = tracker.bgVM()!;
  assert.ok(!bg.myCombatBoard?.cards.some((card) => card.cardId === 'BG_STOLEN'));
  assert.ok(
    bg.heroes
      .find((hero) => hero.isLastCombatOpponent)
      ?.lastBoard?.some((card) => card.cardId === 'BG_STOLEN'),
  );
});

test('Solo：当前对手空盘会覆盖旧对手快照并按空盘模拟', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => ({
    ...defaultSettings('zh-CN'),
    showBgSim: true,
  }));
  tracker.feedPower(
    [
      ...bgFixtureLines(),
      ...fullEntity(20, 'BG_MY_ONLY', 'PLAY', 1, 'MINION', { ATK: 3, HEALTH: 3 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=50 tag=ATK value=100'),
      P('TAG_CHANGE Entity=50 tag=HEALTH value=100'),
    ],
    false,
  );
  const internal = tracker as unknown as {
    beginBgBoardSnap(): void;
    commitBgBoardSnap(): void;
    latestOppBoardCards(): Array<{ cardId: string }> | null;
  };
  assert.ok(internal.latestOppBoardCards()?.some((card) => card.cardId === 'BG22_401'));

  tracker.debugSessions().bg.bgNextOppPid = 3;
  internal.beginBgBoardSnap();
  internal.commitBgBoardSnap();

  assert.deepEqual(internal.latestOppBoardCards(), []);
  const bg = tracker.bgVM()!;
  assert.equal(bg.heroes.find((hero) => hero.isLastCombatOpponent)?.heroCardId, 'BG21_HERO_000');
  assert.deepEqual(bg.heroes.find((hero) => hero.isLastCombatOpponent)?.boards?.at(-1)?.cards, []);
  assert.equal(bg.simResult?.win, 100);
});

test('Solo：无法归属英雄的空盘提交不会回退上次已知对手', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgFixtureLines(),
      P('TAG_CHANGE Entity=50 tag=ATK value=100'),
      P('TAG_CHANGE Entity=50 tag=HEALTH value=100'),
      P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=0'),
    ],
    false,
  );
  const internal = tracker as unknown as {
    beginBgBoardSnap(): void;
    commitBgBoardSnap(): void;
    latestOppBoardCards(): Array<{ cardId: string }> | null;
  };
  assert.ok(internal.latestOppBoardCards()?.some((card) => card.cardId === 'BG22_401'));
  internal.beginBgBoardSnap();
  internal.commitBgBoardSnap();
  assert.deepEqual(internal.latestOppBoardCards(), []);
  assert.equal(
    tracker.bgVM()!.heroes.some((hero) => hero.isLastCombatOpponent),
    false,
  );
});

test('Duo：counts 对手侧排除队友（有/无 NEXT_OPPONENT 都不落到队友）', () => {
  const db = new CardsDb(os.tmpdir());
  for (const withNextOpp of [true, false]) {
    const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
    tracker.feedPower(
      [
        ...bgDuoFixture(withNextOpp),
        // 队友手牌 2 张、交手对手手牌 3 张
        ...fullEntity(70, '', 'HAND', 2, 'INVALID'),
        ...fullEntity(71, '', 'HAND', 2, 'INVALID'),
        ...fullEntity(72, '', 'HAND', 3, 'INVALID'),
        ...fullEntity(73, '', 'HAND', 3, 'INVALID'),
        ...fullEntity(74, '', 'HAND', 3, 'INVALID'),
        P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      ],
      false,
    );
    assert.equal(tracker.oppVM().handSize, 3, `withNextOpp=${withNextOpp}: 对手手牌数不得取队友`);
  }
});

test('MEGA_WINDFURY 关闭：无独立 WINDFURY 连带清 windfury；有独立 tag 则保留', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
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
      // 随从 20：仅超级风怒；随从 21：独立风怒 + 超级风怒
      ...fullEntity(20, 'BG_M_ONLY', 'PLAY', 1, 'MINION', { ATK: 2, HEALTH: 2, MEGA_WINDFURY: 1 }),
      ...fullEntity(21, 'BG_W_BOTH', 'PLAY', 1, 'MINION', {
        ATK: 2,
        HEALTH: 2,
        WINDFURY: 1,
        MEGA_WINDFURY: 1,
      }),
      // 关闭超级风怒（如光环失效）
      P('TAG_CHANGE Entity=20 tag=MEGA_WINDFURY value=0 '),
      P('TAG_CHANGE Entity=21 tag=MEGA_WINDFURY value=0 '),
      // 进入战斗 → myCombatBoard 从战斗缓存重建
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  const mine = tracker.bgVM()?.myCombatBoard?.cards ?? [];
  const megaOnly = mine.find((c) => c.cardId === 'BG_M_ONLY');
  assert.ok(megaOnly);
  assert.equal(megaOnly!.megaWindfury, undefined);
  assert.equal(megaOnly!.windfury, undefined, '无独立 WINDFURY：关闭 MEGA 连带清除');
  const both = mine.find((c) => c.cardId === 'BG_W_BOTH');
  assert.ok(both);
  assert.equal(both!.megaWindfury, undefined);
  assert.equal(both!.windfury, true, '独立 WINDFURY 保留');
});

test('gameOver 清战棋模拟防抖：结束后防抖回调不再触发', async () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => ({ ...defaultSettings('zh-CN'), showBgSim: true }));
  tracker.bgSimDebounceMs = 5;
  tracker.postGameClearMs = 60_000; // 排除清场计时器对 onChange 计数的干扰
  let changes = 0;
  tracker.onChange = () => changes++;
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
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      // 战斗中对手随从入场（live attach 排队防抖模拟），未 commit 直接结束
      ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ATK: 2, HEALTH: 2 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  const after = changes;
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(changes, after, '防抖回调已被 gameOver 取消，不再触发 onChange');
  // 清掉 60s 的 postGame 计时器，避免拖住测试进程退出
  tracker.resetSession();
});

test('parser: ranked game emits PLAY-minion ATK and HEALTH', () => {
  const parser = new PowerLogParser();
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => events.push(e);
  for (const line of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    G('GameType=GT_RANKED'),
    P('FULL_ENTITY - Creating ID=99 CardID=EX1_001'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=HEALTH value=7'),
    P('    tag=ATK value=3'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ]) {
    parser.handleLine(line);
  }
  const combatTags = events.filter(
    (e) => e.type === 'entityTag' && (e.tag === 'HEALTH' || e.tag === 'ATK'),
  ) as Extract<PowerEvent, { type: 'entityTag' }>[];
  assert.ok(
    combatTags.some((e) => e.tag === 'ATK' && e.value === 3),
    'ranked PLAY minion ATK is needed for attack-on-board',
  );
  assert.ok(
    combatTags.some((e) => e.tag === 'HEALTH' && e.value === 7),
    'ranked PLAY minion HEALTH is needed for board ATK/HP',
  );
});

test('tracker: bgVM heroes hp/armor/tier/place + lastBoard; ranked null', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(bgFixtureLines(), false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(bg!.heroes.length >= 2);

  // 按 place 排序：place=1 的 HERO_02 应在前
  const first = bg!.heroes[0];
  assert.equal(first.place, 1);
  assert.equal(first.heroCardId, 'TB_BaconShop_HERO_02');
  // health = HEALTH - DAMAGE = 40 - 15
  assert.equal(first.health, 25);
  assert.equal(first.armor, 3);
  assert.equal(first.techLevel, 2);
  assert.equal(first.isNextOpponent, true);

  const me = bg!.heroes.find((h) => h.heroCardId === 'TB_BaconShop_HERO_01');
  assert.ok(me);
  assert.equal(me!.health, 40);
  assert.equal(me!.armor, 5);
  assert.equal(me!.techLevel, 3);
  assert.equal(me!.place, 2);

  // 对手随从入场 → lastBoard（挂在 nextOpp 或全局槽）
  const withBoard = bg!.heroes.find((h) => h.lastBoard && h.lastBoard.length > 0);
  assert.ok(withBoard, 'expected lastBoard on some hero');
  const ids = withBoard!.lastBoard!.map((c) => c.cardId).sort();
  assert.deepEqual(ids, ['BG22_401', 'BGS_017'].sort());

  // 普通对局 bgVM 为 null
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
  assert.equal(ranked.bgVM(), null);
});

test('tracker: PLAYER_TECH_LEVEL 升高记录 tierUps', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(bgFixtureLines(), false);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
      P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=4 '),
    ],
    false,
  );
  const me = tracker.bgVM()?.heroes.find((h) => h.heroCardId === 'TB_BaconShop_HERO_01');
  assert.ok(me);
  assert.equal(me!.techLevel, 4);
  assert.ok(me!.tierUps?.some((u) => u.tier === 4 && u.turn === 5));
  const upsBefore = me!.tierUps!.length;

  // 同级重复与降级不打点
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=4 '),
      P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    ],
    false,
  );
  const me2 = tracker.bgVM()?.heroes.find((h) => h.heroCardId === 'TB_BaconShop_HERO_01');
  assert.equal(me2!.tierUps!.length, upsBefore, '同级/降级不新增 tierUps');
});

/** 招募阶段战棋对局：不进入战斗收集，便于测场+手三连 */
function bgShopLines(): string[] {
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
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function bgTripleDb(ids: string[]): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(
    ids.map((id, i) => ({
      id,
      dbfId: 200_000 + i,
      name: id,
      cost: 2,
      type: 'MINION',
      techLevel: 2,
    })),
  );
  return db;
}

test('tracker: 场+手恰好 2 只同 cardId 非金随从 → triplesNear', () => {
  const db = bgTripleDb(['BG_TRIPLE_A']);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(20, 'BG_TRIPLE_A', 'PLAY', 1, 'MINION'),
      ...fullEntity(21, 'BG_TRIPLE_A', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const near = tracker.bgVM()?.triplesNear ?? [];
  assert.equal(near.length, 1);
  assert.equal(near[0]!.cardId, 'BG_TRIPLE_A');
});

test('tracker: 卡库未知的新手牌随从按日志 CARDTYPE 提示，未知法术不提示', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(20, 'BG_NEW_PATCH_MINION', 'HAND', 1, 'MINION'),
      ...fullEntity(21, 'BG_NEW_PATCH_MINION', 'HAND', 1, 'MINION'),
      ...fullEntity(30, 'BG_NEW_PATCH_SPELL', 'HAND', 1, 'SPELL'),
      ...fullEntity(31, 'BG_NEW_PATCH_SPELL', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.bgVM()?.triplesNear?.map((x) => x.cardId),
    ['BG_NEW_PATCH_MINION'],
  );
});

test('tracker: 1 场 + 1 手同卡 → triplesNear；3 只 / 金色 _G 不提示', () => {
  const db = bgTripleDb(['BG_TRIPLE_B', 'BG_TRIPLE_C', 'BG_TRIPLE_D', 'BG_TRIPLE_D_G']);
  const shopPlus = (extra: string[]) => {
    const t = new Tracker(db, () => defaultSettings('zh-CN'));
    t.feedPower(
      [...bgShopLines(), ...extra, P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY')],
      false,
    );
    return t.bgVM()?.triplesNear ?? [];
  };

  const handBoard = shopPlus([
    ...fullEntity(20, 'BG_TRIPLE_B', 'PLAY', 1, 'MINION'),
    ...fullEntity(21, 'BG_TRIPLE_B', 'HAND', 1, 'MINION'),
  ]);
  assert.equal(handBoard.length, 1);
  assert.equal(handBoard[0]!.cardId, 'BG_TRIPLE_B');

  const three = shopPlus([
    ...fullEntity(20, 'BG_TRIPLE_C', 'PLAY', 1, 'MINION'),
    ...fullEntity(21, 'BG_TRIPLE_C', 'PLAY', 1, 'MINION'),
    ...fullEntity(22, 'BG_TRIPLE_C', 'PLAY', 1, 'MINION'),
  ]);
  assert.equal(three.length, 0, '三只已成三连，不再提示');

  const golden = shopPlus([
    ...fullEntity(20, 'BG_TRIPLE_D', 'PLAY', 1, 'MINION'),
    ...fullEntity(21, 'BG_TRIPLE_D_G', 'PLAY', 1, 'MINION'),
  ]);
  assert.equal(golden.length, 0, '金色 _G 不与普卡合并计数');
});

test('tracker: PREMIUM 金色实体与重复酒馆法术不产生三连误报', () => {
  const db = bgTripleDb(['BG_TRIPLE_PREMIUM']);
  db.loadFromArray([
    { id: 'BG_TRIPLE_PREMIUM', dbfId: 210_001, name: '普通随从', cost: 2, type: 'MINION' },
    { id: 'BG_SPELL_DUP', dbfId: 210_002, name: '酒馆法术', cost: 2, type: 'SPELL' },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(20, 'BG_TRIPLE_PREMIUM', 'PLAY', 1, 'MINION'),
      ...fullEntity(21, 'BG_TRIPLE_PREMIUM', 'HAND', 1, 'MINION', { PREMIUM: 1 }),
      ...fullEntity(30, 'BG_SPELL_DUP', 'HAND', 1, 'SPELL'),
      ...fullEntity(31, 'BG_SPELL_DUP', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(tracker.bgVM()?.triplesNear ?? [], [], '金色实体和重复法术均不得提示');

  tracker.feedPower(
    [
      ...fullEntity(22, 'BG_TRIPLE_PREMIUM', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.triplesNear?.length, 1, '两只普通随从仍应提示');

  tracker.feedPower([P('TAG_CHANGE Entity=22 tag=PREMIUM value=1 ')], false);
  assert.deepEqual(tracker.bgVM()?.triplesNear ?? [], [], '品质动态升级后提示应立即消失');
});

test('tracker: 战斗收集中冻结 triplesNear；构筑对局 bgVM 为 null', () => {
  const db = bgTripleDb(['BG_TRIPLE_E']);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(20, 'BG_TRIPLE_E', 'PLAY', 1, 'MINION'),
      ...fullEntity(21, 'BG_TRIPLE_E', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.triplesNear?.length, 1);

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(60, 'BG_ENEMY_X', 'PLAY', 2, 'MINION'),
      ...fullEntity(22, 'BG_TRIPLE_E', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const frozen = tracker.bgVM()?.triplesNear ?? [];
  assert.equal(frozen.length, 1, '战斗克隆第三只不得清掉冻结提示');
  assert.equal(frozen[0]!.cardId, 'BG_TRIPLE_E');

  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=X id=60 zone=PLAY zonePos=1 cardId=BG_ENEMY_X player=2] EffectCardId= EffectIndex=-1 Target=[entityName=E id=20 zone=PLAY zonePos=1 cardId=BG_TRIPLE_E player=1] SubOption=-1',
      ),
      P('BLOCK_END'),
      ...fullEntity(23, 'BG_TRIPLE_E', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  const afterAtk = tracker.bgVM()?.triplesNear ?? [];
  assert.equal(afterAtk.length, 1, '首次 ATTACK 后克隆第三只仍应冻结提示');
  assert.equal(afterAtk[0]!.cardId, 'BG_TRIPLE_E');

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=20 tag=ZONE value=GRAVEYARD '),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(tracker.bgVM()?.triplesNear?.length, 1, '战斗中成对随从阵亡不得清掉冻结提示');

  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  assert.equal(
    (tracker.bgVM()?.triplesNear ?? []).length,
    0,
    '回商店后按当前场面重算（克隆+阵亡后不再恰好 2 只）',
  );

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
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      ...fullEntity(41, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.equal(ranked.bgVM(), null);
});

test('tracker: Buddy 两只计入 triplesNear，不被当成英雄', () => {
  const buddy = 'TB_BaconShop_HERO_01_Buddy';
  const db = bgTripleDb([buddy]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(20, buddy, 'PLAY', 1, 'MINION'),
      ...fullEntity(21, buddy, 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.bgVM()?.triplesNear?.map((x) => x.cardId),
    [buddy],
  );
  assert.ok(!tracker.bgVM()?.heroes.some((h) => h.heroCardId === buddy));
});

/** 双方阵容齐备的战斗前夹具（可注入异常实体）：与 bgSimCapture 首例同构 */
function bgCombatLinesWithAnomaly(anomalyCardId?: string): string[] {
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
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', { HEALTH: 40 }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', { HEALTH: 40 }),
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    ...(anomalyCardId ? fullEntity(19, anomalyCardId, 'SETASIDE', 1, 'BATTLEGROUND_ANOMALY') : []),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=3 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=2 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
    ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ATK: 5, HEALTH: 4 }),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=5'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ATK: 3, HEALTH: 3 }),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    // 回到我方回合：提交对手盘面归属并触发模拟刷新（与 bgSimCapture 夹具同构）
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=6'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

test('tracker: 白名单外异常 fail-close——隐藏概率并给出 anomaly 原因（P0-2）', async () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  // BG27_Anomaly_000 不在官方引擎白名单内（引擎源码无该分支）
  tracker.feedPower(bgCombatLinesWithAnomaly('BG27_Anomaly_000'), false);
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.equal(bg!.anomaly?.cardId, 'BG27_Anomaly_000', '异常展示不受 fail-close 影响');
  assert.equal(
    bg!.simUnsupportedReason,
    'anomaly',
    '无法确认引擎支持度的异常必须按 Dark Gift 先例隐藏概率并给出原因标签',
  );
  assert.ok(!bg!.simResult, '白名单外异常不得输出任何引擎的概率');
  assert.equal(bg!.simTiers, undefined, 'fail-close 路径不保留模拟等级（禁用重摆）');
  // 异步 pro 链路（若有）结算后仍必须保持隐藏
  await new Promise((resolve) => setImmediate(resolve));
  const settled = tracker.bgVM();
  assert.equal(settled!.simUnsupportedReason, 'anomaly');
  assert.ok(!settled!.simResult);
});

test('tracker: 白名单内异常——basic 占位与回退一律隐藏，只等 pro（P0-2）', async () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  // BG27_Anomaly_802 在官方引擎白名单内（战吼/亡语双倍分支）
  tracker.feedPower(bgCombatLinesWithAnomaly('BG27_Anomaly_802'), false);
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(bg!.myCombatBoard, '战斗快照管线必须已运行（非因数据缺失而无结果）');
  assert.equal(bg!.anomaly?.cardId, 'BG27_Anomaly_802');
  assert.equal(bg!.simUnsupportedReason, undefined, '白名单内异常不是 unsupported，pro 可跑');
  assert.ok(bg!.simTiers, '模拟上下文保留（重摆走 pro 路径仍可用）');
  assert.ok(!bg!.simResult, 'basic 不建模异常：占位结果必须隐藏');
  // 单测环境 pro 未启用 → 异步返回 null：异常局禁止回退 basic，必须保持隐藏
  await new Promise((resolve) => setImmediate(resolve));
  await new Promise((resolve) => setImmediate(resolve));
  const settled = tracker.bgVM();
  assert.equal(settled!.simUnsupportedReason, undefined);
  assert.ok(!settled!.simResult, 'pro 失败/不可用时异常局不得回退出系统性错误的 basic 估算');
});

/** 无异常对照组：同一夹具下 basic 占位正常出概率（防上面两例因夹具缺数据假绿） */
test('tracker: 无异常对照——同夹具 basic 占位正常输出（含 trinketsUnknown 标注）', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(bgCombatLinesWithAnomaly(undefined), false);
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.ok(bg!.simResult, '对照组必须出 basic 占位概率，证明夹具本身数据齐备');
  assert.equal(bg!.simResult!.engine, 'basic');
  assert.equal(
    bg!.simResult!.trinketsUnknown,
    true,
    '对手饰品不可见即不可证明不存在：结果必须标注乐观偏差（P3-31）',
  );
});

test('tracker: 战棋金币 / 下回合 / 血宝石 / 商店 / 生命曲线 / 战网名', () => {
  const db = bgTripleDb(['BG_SHOP_MINION', 'BG_HAND']);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgShopLines(),
      ...fullEntity(19, 'BG_HAND', 'HAND', 1, 'MINION'),
      ...fullEntity(12, 'TB_BaconShopBob', 'PLAY', 3, 'HERO'),
      ...fullEntity(50, 'BG_SHOP_MINION', 'PLAY', 3, 'MINION'),
      P('TAG_CHANGE Entity=2 tag=RESOURCES value=7'),
      P('TAG_CHANGE Entity=2 tag=BACON_NUM_GOLD_NEXT_TURN value=8'),
      P('TAG_CHANGE Entity=2 tag=BACON_BLOODGEMBUFFATKVALUE value=2'),
      P('TAG_CHANGE Entity=2 tag=BACON_BLOODGEMBUFFHEALTHVALUE value=3'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const bg = tracker.bgVM();
  assert.ok(bg);
  assert.equal(bg!.gold, 7);
  assert.equal(bg!.goldNext, 8);
  assert.equal(bg!.bloodGemAtk, 2);
  assert.equal(bg!.bloodGemHealth, 3);
  assert.ok(bg!.shop?.some((m) => m.cardId === 'BG_SHOP_MINION'));
  assert.ok((bg!.hpCurve?.length ?? 0) >= 1);
  assert.equal(bg!.heroes.find((h) => h.isMine)?.playerName, 'Me#123');
});
