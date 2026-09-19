import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import {
  PARSE_ERROR_ALERT_THRESHOLD,
  PowerLogParser,
  PowerEvent,
  entityIsHero,
  isBattlegroundsType,
} from '../hs/powerLog';
import { normalizeSecretId, secretsEliminatedBy } from '../hs/secrets';
import { defaultSettings } from '../settings';
import { MatchStore } from '../stats';
import { Tracker } from '../tracker';
import {
  bgGameHeader,
  fullEntity,
  G,
  gameHeader,
  L,
  minimalGameHeader,
  mulliganToTurn1,
  P,
  rankedGameInfo,
  secretEntity,
} from './fixtures/powerLog';
import { newParserHarness } from './fixtures/tracker';

function fixtureLines(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(22, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    ...rankedGameInfo(),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 我方调度抽牌：实体 20 揭示为 CS2_029 并进入手牌
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    // 对手暗抽：实体 30 进手牌（不揭示）
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    // 我打出 CS2_029
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
    ),
    P('BLOCK_END'),
    // 对手打出：block 内先揭示再入场
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
    ),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_030',
    ),
    P('    tag=ZONE value=PLAY'),
    P('BLOCK_END'),
    // 对局结束
    P('TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('parser: local player, zones, plays, result', () => {
  const { parser, events } = newParserHarness();
  for (const line of fixtureLines()) parser.handleLine(line);

  const local = events.find((e) => e.type === 'localPlayer');
  assert.ok(local && local.type === 'localPlayer');
  assert.equal(local.playerId, 1);
  assert.equal(local.name, 'Me#123');

  const heroes = events.filter((e) => e.type === 'hero');
  assert.deepEqual(
    heroes.map((h) => h.type === 'hero' && [h.playerId, h.heroCardId]),
    [
      [1, 'HERO_08'],
      [2, 'HERO_01'],
    ],
  );

  const myDraw = events.find(
    (e) => e.type === 'zone' && e.entityId === 20 && e.from === 'DECK' && e.to === 'HAND',
  );
  assert.ok(myDraw && myDraw.type === 'zone');
  assert.equal(myDraw.cardId, 'CS2_029');
  assert.equal(myDraw.controller, 1);
  assert.ok(myDraw.duringMulligan);

  const oppPlay = events.find(
    (e) => e.type === 'zone' && e.entityId === 30 && e.from === 'HAND' && e.to === 'PLAY',
  );
  assert.ok(oppPlay && oppPlay.type === 'zone');
  assert.equal(oppPlay.cardId, 'CS2_030');
  assert.ok(oppPlay.beingPlayed);

  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'WON');
  assert.equal(over.myName, 'Me#123');
  assert.equal(over.oppName, 'Rival#456');

  const mullEvents = events.filter((e) => e.type === 'mulligan');
  assert.deepEqual(
    mullEvents.map((e) => e.type === 'mulligan' && e.active),
    [true, false],
  );
});

test('tracker: aggregates opponent plays and match record', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  tracker.feedPower(fixtureLines(), false);

  const opp = tracker.oppVM();
  assert.equal(opp.played.length, 1);
  assert.equal(opp.played[0].cardId, 'CS2_030');
  assert.equal(opp.played[0].count, 1);
  assert.equal(opp.name, 'Rival#456');

  const game = tracker.gameVM();
  assert.equal(game.inGame, false);
  assert.equal(game.result, 'WON');
  assert.equal(game.turn, 1);

  assert.equal(recorded.length, 1);
  const rec = recorded[0] as Record<string, unknown>;
  assert.equal(rec.result, 'WON');
  assert.equal(rec.gameType, 'GT_RANKED');
  assert.equal(rec.oppName, 'Rival#456');
});

test('parser: PLAYSTATE with numeric entity refs', () => {
  const { parser, events } = newParserHarness();
  const lines = [
    ...minimalGameHeader(),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=CONCEDED '),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
  for (const l of lines) parser.handleLine(l);
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'LOST');
  // 数字引用不应污染玩家名
  assert.equal(over.oppName, undefined);
  const tags = (cardType?: string) => {
    const m = new Map<string, string>();
    if (cardType) m.set('CARDTYPE', cardType);
    return m;
  };
  assert.equal(entityIsHero({ cardId: 'HERO_08', tags: tags('HERO') }), true);
  assert.equal(entityIsHero({ cardId: 'HERO_08', tags: tags('MINION') }), false);
  assert.equal(entityIsHero({ cardId: 'TB_BaconShop_HERO_01', tags: tags() }), true);
  assert.equal(entityIsHero({ cardId: 'TB_BaconShop_HERO_01_Buddy', tags: tags() }), false);
  assert.equal(entityIsHero({ cardId: 'BGDUO_HERO_01', tags: tags() }), true);
  assert.equal(entityIsHero({ cardId: '', tags: tags() }), false);
  assert.equal(isBattlegroundsType('GT_BATTLEGROUNDS_DUO'), true);
  assert.equal(isBattlegroundsType('GT_RANKED'), false);
  assert.equal(isBattlegroundsType(undefined), false);
});

test('secrets: trigger table & id normalization', () => {
  assert.ok(secretsEliminatedBy('ATTACK_HERO').includes('EX1_289')); // 寒冰护体
  // 毒蛇陷阱是召唤类：需确认奥秘方有空位
  assert.ok(secretsEliminatedBy('ATTACK_MINION', { ownerMinionsInPlay: 3 }).includes('EX1_554'));
  assert.ok(!secretsEliminatedBy('ATTACK_MINION').includes('EX1_554'));
  assert.equal(normalizeSecretId('CORE_EX1_611'), 'EX1_611');
  assert.equal(normalizeSecretId('WON_018'), 'EX1_609'); // Caverns of Time 狙击

  // 条件型奥秘：无上下文（无法确认条件）时一律不排除
  assert.ok(!secretsEliminatedBy('MINION_PLAYED').includes('EX1_294')); // 镜像实体
  // 对手场未满 → 镜像实体本应触发 → 可排除
  assert.ok(secretsEliminatedBy('MINION_PLAYED', { ownerMinionsInPlay: 0 }).includes('EX1_294'));
  // 对手场满 7 → 镜像实体不触发是正常的 → 不得排除
  assert.ok(!secretsEliminatedBy('MINION_PLAYED', { ownerMinionsInPlay: 7 }).includes('EX1_294'));
  // 崇高牺牲同理（攻击类触发 + 场面条件）
  assert.ok(secretsEliminatedBy('ATTACK_ANY', { ownerMinionsInPlay: 3 }).includes('EX1_130'));
  assert.ok(!secretsEliminatedBy('ATTACK_ANY', { ownerMinionsInPlay: 7 }).includes('EX1_130'));

  // WC_033 公正审判：敌方随从攻击即触发，无场面条件
  assert.ok(secretsEliminatedBy('ATTACK_BY_MINION').includes('WC_033'));
  assert.ok(!secretsEliminatedBy('MINION_PLAYED', { actorMinionsInPlay: 3 }).includes('WC_033'));
  // LOE_027 神圣试炼：打出随从触发，且打出前场上已有 ≥3 个随从
  assert.ok(!secretsEliminatedBy('ATTACK_BY_MINION').includes('LOE_027'));
  assert.ok(secretsEliminatedBy('MINION_PLAYED', { actorMinionsInPlay: 3 }).includes('LOE_027'));
  assert.ok(!secretsEliminatedBy('MINION_PLAYED', { actorMinionsInPlay: 2 }).includes('LOE_027'));
  assert.ok(!secretsEliminatedBy('MINION_PLAYED', { actorMinionsInPlay: 0 }).includes('LOE_027'));
  assert.ok(!secretsEliminatedBy('MINION_PLAYED').includes('LOE_027'));

  // 复仇：无法确认"死亡后仍有存活友方随从"（群体死亡逐条到达），永不自动排除
  assert.ok(
    !secretsEliminatedBy('OPP_MINION_DIED', { ownerMinionsInPlay: 5, ownerHandSize: 0 }).includes(
      'FP1_020',
    ),
  );
  // 救赎无场面条件，照常排除
  // 救赎/轮回：死亡随从带亡语（可能补满场）时不排除；无亡语时可排除
  assert.ok(
    secretsEliminatedBy('OPP_MINION_DIED', { diedHasDeathrattle: false }).includes('EX1_136'),
  );
  assert.ok(
    !secretsEliminatedBy('OPP_MINION_DIED', { diedHasDeathrattle: true }).includes('EX1_136'),
  );
  assert.ok(!secretsEliminatedBy('OPP_MINION_DIED').includes('EX1_136'));
  assert.ok(
    secretsEliminatedBy('OPP_MINION_DIED', { diedHasDeathrattle: false }).includes('AT_002'),
  );
  assert.ok(
    !secretsEliminatedBy('OPP_MINION_DIED', { diedHasDeathrattle: true }).includes('AT_002'),
  );
  // 战术撤离：手牌满时不排除
  assert.ok(secretsEliminatedBy('OPP_MINION_DIED', { ownerHandSize: 9 }).includes('CFM_800'));
  assert.ok(!secretsEliminatedBy('OPP_MINION_DIED', { ownerHandSize: 10 }).includes('CFM_800'));

  // AT_073 争强好胜：我方结束回合时对手场上有随从才可排除
  assert.ok(secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 1 }).includes('AT_073'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 0 }).includes('AT_073'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN').includes('AT_073'));
  // DMF_236 我的天啊：施放法术即可排除
  assert.ok(secretsEliminatedBy('SPELL_PLAYED').includes('DMF_236'));

  // 召唤类奥秘：奥秘方场满 7 不触发 → 不可排除；未满可排除；无上下文不排除
  for (const [id, trig] of [
    ['KAR_004', 'SPELL_PLAYED'],
    ['ICC_200', 'ATTACK_MINION'],
    ['BT_203', 'ATTACK_MINION'],
    ['LOOT_079', 'ATTACK_HERO'],
    ['NX2_013', 'MINION_PLAYED'],
    ['DMF_513', 'ATTACK_HERO_BY_MINION'],
  ] as const) {
    assert.ok(
      secretsEliminatedBy(trig, { ownerMinionsInPlay: 6 }).includes(id),
      `${id} 未满场可排除`,
    );
    assert.ok(
      !secretsEliminatedBy(trig, { ownerMinionsInPlay: 7 }).includes(id),
      `${id} 满场不可排除`,
    );
    assert.ok(!secretsEliminatedBy(trig).includes(id), `${id} 无上下文不排除`);
  }
  // 叛变：攻击者需有相邻随从（我方 ≥2）
  assert.ok(
    secretsEliminatedBy('ATTACK_HERO_BY_MINION', { actorMinionsInPlay: 2 }).includes('LOOT_210'),
  );
  assert.ok(
    !secretsEliminatedBy('ATTACK_HERO_BY_MINION', { actorMinionsInPlay: 1 }).includes('LOOT_210'),
  );
  // 压感陷阱：动作方需有随从
  assert.ok(secretsEliminatedBy('SPELL_PLAYED', { actorMinionsInPlay: 1 }).includes('ULD_152'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED', { actorMinionsInPlay: 0 }).includes('ULD_152'));
  // 永不屈服：奥秘方需有随从
  assert.ok(secretsEliminatedBy('SPELL_PLAYED', { ownerMinionsInPlay: 1 }).includes('DAL_570'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED', { ownerMinionsInPlay: 0 }).includes('DAL_570'));
  // 诈死：奥秘方手满不触发
  assert.ok(secretsEliminatedBy('OPP_MINION_DIED', { ownerHandSize: 9 }).includes('LOOT_204'));
  assert.ok(!secretsEliminatedBy('OPP_MINION_DIED', { ownerHandSize: 10 }).includes('LOOT_204'));
  // 军备宝箱：条件（手牌内有随从）日志不可知 → 永不自动排除
  assert.ok(
    !secretsEliminatedBy('MINION_PLAYED', {
      actorMinionsInPlay: 5,
      ownerMinionsInPlay: 0,
      ownerHandSize: 5,
    }).includes('CFM_026'),
  );
  // 抄袭：动作方本回合打出过牌才可排除
  assert.ok(
    secretsEliminatedBy('END_MY_TURN', { actorCardsPlayedThisTurn: 2 }).includes('SCH_706'),
  );
  assert.ok(
    !secretsEliminatedBy('END_MY_TURN', { actorCardsPlayedThisTurn: 0 }).includes('SCH_706'),
  );
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 3 }).includes('SCH_706'));
  // 自动防御矩阵：目标已带圣盾则不触发 → 不排除；无盾可排除；未知不排除
  assert.ok(
    secretsEliminatedBy('ATTACK_MINION', { targetHasDivineShield: false }).includes('BOT_908'),
  );
  assert.ok(
    !secretsEliminatedBy('ATTACK_MINION', { targetHasDivineShield: true }).includes('BOT_908'),
  );
  assert.ok(!secretsEliminatedBy('ATTACK_MINION').includes('BOT_908'));
  // 误导：英雄攻击（可能无第三方目标）不排除；随从攻击可排除
  assert.ok(secretsEliminatedBy('ATTACK_HERO', { attackerIsHero: false }).includes('EX1_533'));
  assert.ok(!secretsEliminatedBy('ATTACK_HERO', { attackerIsHero: true }).includes('EX1_533'));
  // 法术共鸣/邪恶计谋：奥秘方满手不触发
  assert.ok(secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 9 }).includes('UNG_024'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 10 }).includes('UNG_024'));
  assert.ok(secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 9 }).includes('BT_709'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 10 }).includes('BT_709'));
  // 绿洲盟军：需奥秘方有空位 + 动作方回合（Hysteria 式敌回合攻击不排除）
  assert.ok(
    secretsEliminatedBy('ATTACK_MINION', { ownerMinionsInPlay: 3, isActorTurn: true }).includes(
      'BAR_812',
    ),
  );
  assert.ok(
    !secretsEliminatedBy('ATTACK_MINION', { ownerMinionsInPlay: 3, isActorTurn: false }).includes(
      'BAR_812',
    ),
  );
  assert.ok(
    !secretsEliminatedBy('ATTACK_MINION', { ownerMinionsInPlay: 7, isActorTurn: true }).includes(
      'BAR_812',
    ),
  );
  // 占格口径：随从 6 + 地标 1 = 满场，召唤类不排除（缺占格字段时回退随从数）
  assert.ok(
    !secretsEliminatedBy('MINION_PLAYED', {
      ownerMinionsInPlay: 6,
      ownerBoardOccupancy: 7,
    }).includes('EX1_294'),
  );
  assert.ok(
    secretsEliminatedBy('MINION_PLAYED', {
      ownerMinionsInPlay: 6,
      ownerBoardOccupancy: 6,
    }).includes('EX1_294'),
  );

  // 2026 标准新奥秘：秘法误导（敌方随从攻击，无条件）
  assert.ok(secretsEliminatedBy('ATTACK_BY_MINION').includes('JAIL_315'));
  assert.ok(!secretsEliminatedBy('MINION_PLAYED').includes('JAIL_315'));
  // 捕鼠陷阱：一回合第 3 张牌 + 奥秘方有空位
  assert.ok(
    secretsEliminatedBy('SPELL_PLAYED', {
      actorCardsPlayedThisTurn: 3,
      ownerMinionsInPlay: 2,
    }).includes('GIL_577'),
  );
  assert.ok(
    !secretsEliminatedBy('SPELL_PLAYED', {
      actorCardsPlayedThisTurn: 2,
      ownerMinionsInPlay: 2,
    }).includes('GIL_577'),
  );
  assert.ok(
    !secretsEliminatedBy('SPELL_PLAYED', {
      actorCardsPlayedThisTurn: 3,
      ownerMinionsInPlay: 7,
    }).includes('GIL_577'),
  );
  // 否决动议：出牌计数门，无场地条件
  assert.ok(
    secretsEliminatedBy('MINION_PLAYED', { actorCardsPlayedThisTurn: 3 }).includes('MAW_010'),
  );
  assert.ok(
    !secretsEliminatedBy('MINION_PLAYED', { actorCardsPlayedThisTurn: 2 }).includes('MAW_010'),
  );
  // Hidden Wisdom：第 3 张牌，无场地；Galloping Savior 还需空位
  assert.ok(
    secretsEliminatedBy('SPELL_PLAYED', {
      actorCardsPlayedThisTurn: 3,
      ownerMinionsInPlay: 2,
    }).includes('GIL_903'),
  );
  assert.ok(
    !secretsEliminatedBy('SPELL_PLAYED', {
      actorCardsPlayedThisTurn: 2,
      ownerMinionsInPlay: 2,
    }).includes('GIL_903'),
  );
  assert.ok(
    secretsEliminatedBy('MINION_PLAYED', {
      actorCardsPlayedThisTurn: 3,
      ownerMinionsInPlay: 2,
    }).includes('BAR_550'),
  );
  assert.ok(
    !secretsEliminatedBy('MINION_PLAYED', {
      actorCardsPlayedThisTurn: 3,
      ownerMinionsInPlay: 7,
    }).includes('BAR_550'),
  );
  // Emergency Maneuvers：空位且死亡随从无亡语
  assert.ok(
    secretsEliminatedBy('OPP_MINION_DIED', {
      ownerMinionsInPlay: 3,
      diedHasDeathrattle: false,
    }).includes('TSC_929'),
  );
  assert.ok(
    !secretsEliminatedBy('OPP_MINION_DIED', {
      ownerMinionsInPlay: 3,
      diedHasDeathrattle: true,
    }).includes('TSC_929'),
  );
  // Perjury / Bargain Bin：满手不排除
  assert.ok(secretsEliminatedBy('END_MY_TURN', { ownerHandSize: 9 }).includes('MAW_018'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { ownerHandSize: 10 }).includes('MAW_018'));
  assert.ok(secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 8 }).includes('MIS_105'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED', { ownerHandSize: 10 }).includes('MIS_105'));
  // 无穷烈焰：敌方回合结束需其有随从
  assert.ok(secretsEliminatedBy('END_MY_TURN', { actorMinionsInPlay: 1 }).includes('END_024'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { actorMinionsInPlay: 0 }).includes('END_024'));
  // 召唤结界：奥秘方有随从 + 有空位
  assert.ok(secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 2 }).includes('DEEP_000'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 0 }).includes('DEEP_000'));
  // 打开兽笼：恰好两个随从；场上有未知实体时不得用下界 ===2 排除
  assert.ok(secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 2 }).includes('DMF_123'));
  assert.ok(!secretsEliminatedBy('END_MY_TURN', { ownerMinionsInPlay: 3 }).includes('DMF_123'));
  assert.ok(
    !secretsEliminatedBy('END_MY_TURN', {
      ownerMinionsInPlay: 2,
      ownerHasUnknownInPlay: true,
    }).includes('DMF_123'),
  );
  // 失时往生/暗藏深意/双面生意：条件不可知，永不自动排除
  assert.ok(
    !secretsEliminatedBy('OPP_MINION_DIED', { diedHasDeathrattle: false }).includes('TIME_620'),
  );
  assert.ok(
    !secretsEliminatedBy('END_MY_TURN', {
      ownerMinionsInPlay: 2,
      actorCardsPlayedThisTurn: 5,
    }).includes('JAM_003'),
  );
  assert.ok(
    !secretsEliminatedBy('END_MY_TURN', {
      ownerMinionsInPlay: 2,
      actorCardsPlayedThisTurn: 5,
    }).includes('REV_825'),
  );
  // Azerite Vein：本回合入手才排除；满手 / 未知入手回合不排除
  assert.ok(
    secretsEliminatedBy('CARD_PLAYED', {
      playedEnteredHandThisTurn: true,
      ownerHandSize: 5,
    }).includes('WW_422'),
  );
  assert.ok(
    !secretsEliminatedBy('CARD_PLAYED', {
      playedEnteredHandThisTurn: false,
      ownerHandSize: 5,
    }).includes('WW_422'),
  );
  assert.ok(!secretsEliminatedBy('CARD_PLAYED', { ownerHandSize: 5 }).includes('WW_422'));
  assert.ok(
    !secretsEliminatedBy('CARD_PLAYED', {
      playedEnteredHandThisTurn: true,
      ownerHandSize: 10,
    }).includes('WW_422'),
  );
  // Shenanigans：本回合第 2 张抽牌
  assert.ok(secretsEliminatedBy('CARD_DRAWN', { actorCardsDrawnThisTurn: 2 }).includes('YOP_017'));
  assert.ok(!secretsEliminatedBy('CARD_DRAWN', { actorCardsDrawnThisTurn: 1 }).includes('YOP_017'));
  assert.ok(!secretsEliminatedBy('CARD_DRAWN').includes('YOP_017'));
  // Ice Block / Spellbender / Reckoning 仍不自动排除
  assert.ok(!secretsEliminatedBy('ATTACK_HERO').includes('EX1_295'));
  assert.ok(!secretsEliminatedBy('SPELL_PLAYED').includes('tt_010'));
  assert.ok(!secretsEliminatedBy('ATTACK_BY_MINION').includes('CS3_016'));
});

test('parser: 实体未定义时的首个 TAG_CHANGE ZONE 按 CREATED→value 发出', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    // 实体 88 从未经 FULL_ENTITY 定义（日志中途开始跟踪等），直接数字引用 TAG_CHANGE
    P('TAG_CHANGE Entity=88 tag=CONTROLLER value=2 '),
    P('TAG_CHANGE Entity=88 tag=ZONE value=HAND '),
  ]) {
    parser.handleLine(l);
  }
  const zev = events.find((e) => e.type === 'zone' && e.entityId === 88);
  assert.ok(zev && zev.type === 'zone', '首个 ZONE 赋值不应被丢弃');
  assert.equal(zev.from, 'CREATED');
  assert.equal(zev.to, 'HAND');
  assert.equal(zev.controller, 2);
  // GameEntity / 玩家实体的初始 ZONE 不应产生 zone 事件
  assert.ok(
    !events.some(
      (e) => e.type === 'zone' && (e.entityId === 1 || e.entityId === 2 || e.entityId === 3),
    ),
  );
});

test('parser attack event + tracker secret lifecycle', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const events: PowerEvent[] = [];
  const origHandler = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    origHandler(e);
  };

  // 开局部分（复用主 fixture 到 MAIN_READY）
  const header = fixtureLines().slice(
    0,
    fixtureLines().findIndex((l) => l.includes('BLOCK_START')),
  );
  tracker.feedPower(header, false);

  // 对手盖下一个隐藏奥秘
  tracker.feedPower(
    [...secretEntity(50, 2), P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')],
    false,
  );
  assert.equal(tracker.secretVM()?.count, 1);

  // 我用随从攻击对方英雄 → 应发出 attack 事件
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_01 player=2] SubOption=-1',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  const atk = events.find((e) => e.type === 'attack');
  assert.ok(atk && atk.type === 'attack');
  assert.equal(atk.attackerController, 1);
  assert.equal(atk.attackerIsHero, false);
  assert.equal(atk.targetController, 2);
  assert.equal(atk.targetIsHero, true);
  assert.equal(tracker.secretVM()?.count, 1);

  // 手动排除/恢复不崩溃
  tracker.toggleSecret('EX1_289');
  tracker.toggleSecret('EX1_289');

  // 奥秘被揭示 → 从跟踪移除
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] CardID=EX1_289',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    ],
    false,
  );
  assert.equal(tracker.secretVM(), null);
});

test('tracker: catchup does not record matches', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);
  tracker.feedPower(fixtureLines(), true);
  assert.equal(recorded.length, 0);
  // 追赶回放到"对局已结束"状态：残留立即清空（应用重启在结算画面时给干净界面）
  assert.equal(tracker.gameVM().result, undefined);
  assert.equal(tracker.gameVM().inGame, false);
  assert.equal(tracker.oppVM().played.length, 0);
});

test('tracker: 带日志会话键的冷启动 catchup 仅幂等补记最近完整对局一次', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-catchup-match-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'matches.json');
  const replay = (store: MatchStore) => {
    const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
    tracker.resetSession(path.join(dir, 'Hearthstone_2026_08_13_1'));
    tracker.onMatch = (match) => {
      store.appendUnique(match);
    };
    tracker.feedPower(fixtureLines(), true);
  };

  replay(new MatchStore(file));
  const reloaded = new MatchStore(file);
  replay(reloaded);
  assert.equal(reloaded.list().length, 1);
  assert.match(reloaded.list()[0]!.sourceKey ?? '', /^[0-9a-f]{64}$/);
});

test('parser: malformed lines do not throw and do not abort subsequent lines', () => {
  const { parser, events } = newParserHarness();

  const start = [...minimalGameHeader()];
  for (const l of start) parser.handleLine(l);

  const junk = [
    'not a log line at all',
    P('TAG_CHANGE Entity=GameEntity tag=STEP'), // 缺 value
    P('SHOW_ENTITY - Updating Entity=[broken'),
    P('FULL_ENTITY - Creating ID=notANumber CardID='),
    P('TRANSFORMING_ENTITY - garbage'),
    P('HIDE_ENTITY - Entity=1 tag=ZONE'), // 缺 value
    P('tag=ZONE'), // 缺 value
    P('BLOCK_START BlockType=PLAY'),
  ];
  for (const l of junk) {
    assert.doesNotThrow(() => parser.handleLine(l));
  }

  // 畸形行之后仍能继续解析
  parser.handleLine(G('PlayerID=1, PlayerName=Me#123'));
  parser.handleLine(G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'));
  assert.ok(events.some((e) => e.type === 'gameStart'));
  assert.ok(events.some((e) => e.type === 'localPlayer'));
});

test('parser: onEvent throw on one line does not abort the loop', () => {
  const parser = new PowerLogParser();
  let n = 0;
  const events: PowerEvent[] = [];
  parser.onEvent = (e) => {
    n++;
    if (n === 1) throw new Error('boom');
    events.push(e);
  };
  assert.doesNotThrow(() => parser.handleLine(P('CREATE_GAME')));
  parser.handleLine(P('    GameEntity EntityID=1'));
  parser.handleLine(P('        tag=CARDTYPE value=GAME'));
  parser.handleLine(P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'));
  parser.handleLine(P('        tag=CARDTYPE value=PLAYER'));
  parser.handleLine(G('PlayerID=1, PlayerName=Me#123'));
  parser.handleLine(G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'));
  assert.ok(events.some((e) => e.type === 'localPlayer'));
});

/**
 * 双方均为真实昵称、同批打印的完整对局（观战/好友局形态）：Alice(PlayerID=1) 胜、Bob(PlayerID=2) 负。
 * localPid 决定调度期谁的手牌被 SHOW_ENTITY 揭示（真实日志只揭示本地玩家的手牌）。
 */
function bothNamedGameLines(gameType = 'GT_RANKED', localPid: 1 | 2 = 1): string[] {
  const deckEntity = localPid === 1 ? 20 : 30;
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G(`GameType=${gameType}`),
    G('FormatType=FT_STANDARD'),
    G('PlayerID=1, PlayerName=Alice#111'),
    G('PlayerID=2, PlayerName=Bob#222'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      `SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=${deckEntity} zone=DECK zonePos=0 cardId= player=${localPid}] CardID=CS2_029`,
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    P('TAG_CHANGE Entity=Bob#222 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Alice#111 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
}

test('观战：==== Begin Spectating 标记下不记战绩，End Spectator 后恢复', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const events: PowerEvent[] = [];
  const orig = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    orig(e);
  };
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);

  // 观战局：双方均有真实昵称且无本地特权揭示（观战双方对等）
  tracker.feedPower([L('==== Begin Spectating 1st player ===='), ...bothNamedGameLines()], false);
  const over1 = events.find((e) => e.type === 'gameOver');
  assert.ok(over1 && over1.type === 'gameOver');
  assert.equal(over1.localResolved, false, '观战局 localPlayer 不可信');
  assert.equal(over1.spectated, true);
  assert.equal(recorded.length, 0, '观战局不得记入战绩');
  // 记牌 UI 仍尽力显示结果
  assert.ok(tracker.gameVM().result);

  // 同一观战会话第二局（无新标记行）仍不记
  tracker.feedPower(bothNamedGameLines(), false);
  assert.equal(recorded.length, 0, '观战会话跨局保持');

  // 退出观战后，正常天梯局照常记录
  tracker.feedPower([L('==== End Spectator Mode ====')], false);
  tracker.feedPower(fixtureLines(), false);
  assert.equal(recorded.length, 1, '退出观战后恢复记录');
});

test('好友局（双方真实名+名字先解析）照常记录；AI/教程局不记', () => {
  const db = new CardsDb(os.tmpdir());
  // 好友局：双真实名，第一个名字暂定 local，调度期揭示的也是 PlayerID=1 的手牌（交叉校验一致）→ 可记
  const friendly = new Tracker(db, () => defaultSettings('zh-CN'));
  const recF: unknown[] = [];
  friendly.onMatch = (m) => recF.push(m);
  const evF: PowerEvent[] = [];
  const origF = friendly.power.onEvent;
  friendly.power.onEvent = (e) => {
    evF.push(e);
    origF(e);
  };
  friendly.feedPower(bothNamedGameLines('GT_VS_FRIEND', 1), false);
  assert.equal(recF.length, 1, 'GT_VS_FRIEND 保留记录');
  const overF = evF.find((e) => e.type === 'gameOver');
  assert.ok(overF && overF.type === 'gameOver');
  assert.equal(overF.localResolved, true);
  assert.equal(overF.result, 'WON', 'Alice(本地) 胜');
  assert.equal(overF.myName, 'Alice#111');
  assert.equal(overF.oppName, 'Bob#222');
  const recordF = recF[0] as Record<string, unknown>;
  assert.equal(recordF.result, 'WON');
  assert.equal(recordF.myName, 'Alice#111');
  assert.equal(recordF.oppName, 'Bob#222');

  // AI 练习局 / 教程局：即使 localPlayer 可信也不记
  for (const gt of ['GT_VS_AI', 'GT_TUTORIAL']) {
    const t = new Tracker(db, () => defaultSettings('zh-CN'));
    const rec: unknown[] = [];
    t.onMatch = (m) => rec.push(m);
    const lines = fixtureLines().map((l) => l.replace('GameType=GT_RANKED', `GameType=${gt}`));
    t.feedPower(lines, false);
    assert.equal(rec.length, 0, `${gt} 不得记战绩`);
    assert.ok(t.gameVM().result, '结果仍展示');
  }
});

test('localPlayer 未解析或仅弱启发解析时 gameOver 不记战绩', () => {
  const db = new CardsDb(os.tmpdir());

  // 场景一：双方名字均未知 → localPlayerId 恒 0
  const t1 = new Tracker(db, () => defaultSettings('zh-CN'));
  const rec1: unknown[] = [];
  t1.onMatch = (m) => rec1.push(m);
  const ev1: PowerEvent[] = [];
  const orig1 = t1.power.onEvent;
  t1.power.onEvent = (e) => {
    ev1.push(e);
    orig1(e);
  };
  t1.feedPower(
    [
      ...minimalGameHeader(),
      G('PlayerID=1, PlayerName=UNKNOWN HUMAN PLAYER'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  const over1 = ev1.find((e) => e.type === 'gameOver');
  assert.ok(over1 && over1.type === 'gameOver');
  assert.equal(over1.localResolved, false, 'localPlayerId=0 不可信');
  assert.equal(rec1.length, 0);

  // 场景二：无名字行，仅靠 turn≤1 手牌揭示的弱启发解析 local → 记牌可用但不记战绩
  const t2 = new Tracker(db, () => defaultSettings('zh-CN'));
  const rec2: unknown[] = [];
  t2.onMatch = (m) => rec2.push(m);
  const ev2: PowerEvent[] = [];
  const orig2 = t2.power.onEvent;
  t2.power.onEvent = (e) => {
    ev2.push(e);
    orig2(e);
  };
  t2.feedPower(
    [
      ...minimalGameHeader(),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      // 调度阶段我的手牌被揭示 → 弱启发解析 localPlayer=1
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  const local2 = ev2.find((e) => e.type === 'localPlayer');
  assert.ok(local2 && local2.type === 'localPlayer', '弱启发仍解析 localPlayer（记牌可用）');
  assert.equal(local2.playerId, 1);
  const over2 = ev2.find((e) => e.type === 'gameOver');
  assert.ok(over2 && over2.type === 'gameOver');
  assert.equal(over2.localResolved, false, '仅弱启发解析不可信');
  assert.equal(rec2.length, 0);
});

test('CREATE_GAME 先揭示起手、后打印唯一 BattleTag：升级 localViaNames 并记战绩', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: { result: string; myName?: string }[] = [];
  tracker.onMatch = (m) => recorded.push(m);
  const events: PowerEvent[] = [];
  const orig = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    orig(e);
  };
  tracker.feedPower(
    [
      ...minimalGameHeader(),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
      // 现行客户端：起手 SHOW 在 DebugPrintGame 名字行之前
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
      ),
      P('    tag=ZONE value=HAND'),
      G('GameType=GT_UNDERGROUND_ARENA'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.localResolved, true, '唯一 BattleTag 与弱启发同 pid 应升级');
  assert.equal(recorded.length, 1);
  assert.equal(recorded[0]!.result, 'WON');
  assert.equal(recorded[0]!.myName, 'Me#123');
});

test('重连恢复：无 CREATE_GAME 的实体快照合成伪对局开始，可跟踪但不记战绩', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);
  const events: PowerEvent[] = [];
  const orig = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    orig(e);
  };

  // 重连快照（新日志目录从对局中间续写）：GameEntity 定义直接出现，无 CREATE_GAME。
  // logWatcher 会把这些行按 catchup=true 回放
  tracker.feedPower(
    [
      P('    GameEntity EntityID=1'),
      P('        tag=CARDTYPE value=GAME'),
      P('        tag=TURN value=7'),
      P('        tag=STEP value=MAIN_ACTION'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('GameType=GT_RANKED'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      // 快照重放：我方手牌（可见）+ 双方牌库（隐藏）
      ...fullEntity(40, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...fullEntity(41, '', 'DECK', 1, 'INVALID'),
      ...fullEntity(42, '', 'DECK', 2, 'INVALID'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    true,
  );
  assert.ok(
    events.some((e) => e.type === 'gameStart'),
    '快照头应合成 gameStart',
  );
  assert.equal(tracker.gameVM().inGame, true, '重连局恢复跟踪');
  assert.equal(tracker.gameVM().turn, 7);
  assert.equal(tracker.oppVM().deckCount, 1, '快照中的牌库计数可用');

  // 之后正常续写至对局结束（live 行）：合成局战绩不可信，不记
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=3 tag=PLAYSTATE value=LOST '),
      P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON '),
      P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ],
    false,
  );
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.result, 'WON', '结果仍解析（记牌 UI 展示）');
  assert.equal(over.localResolved, false, '重连合成局战绩不可信');
  assert.equal(recorded.length, 0, '重连局不记战绩');

  // 合成局结束后，下一局正常 CREATE_GAME 照常记录
  tracker.feedPower(fixtureLines(), false);
  assert.equal(recorded.length, 1);
});

test('快照重放：running 中重复 FULL_ENTITY Creating 同 ZONE 不双发，异 ZONE 按移动发一次', () => {
  const { parser, events } = newParserHarness();
  const header = [
    ...gameHeader({ zonePlay: false, heroEntity: false }),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    ...fullEntity(40, 'CS2_029', 'HAND', 1, 'SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
  for (const l of header) parser.handleLine(l);
  const zonesOf40 = () => events.filter((e) => e.type === 'zone' && e.entityId === 40);
  assert.equal(zonesOf40().length, 1, '初次创建发一次 CREATED→HAND');

  // 快照对齐：同实体同 ZONE 再次 Creating → 不发 zone 事件
  for (const l of [
    ...fullEntity(40, 'CS2_029', 'HAND', 1, 'SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  assert.equal(zonesOf40().length, 1, '快照对齐不得双计数');

  // 快照携带不同 ZONE → 按 TAG_CHANGE 语义只发一次 HAND→PLAY
  for (const l of [
    ...fullEntity(40, 'CS2_029', 'PLAY', 1, 'SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const z = zonesOf40();
  assert.equal(z.length, 2);
  const last = z[z.length - 1];
  assert.ok(last.type === 'zone');
  assert.equal(last.from, 'HAND');
  assert.equal(last.to, 'PLAY');

  // 暗实体经快照携带 cardId 揭示：补发 reveal
  for (const l of [
    ...fullEntity(50, '', 'DECK', 2, 'INVALID'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  for (const l of [
    ...fullEntity(50, 'CS2_030', 'DECK', 2, 'SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  assert.ok(
    events.some((e) => e.type === 'reveal' && e.entityId === 50 && e.cardId === 'CS2_030'),
    '快照揭示暗实体应发 reveal',
  );
  assert.equal(
    events.filter((e) => e.type === 'zone' && e.entityId === 50).length,
    1,
    '同 ZONE 快照不发 zone',
  );

  for (const l of [
    ...fullEntity(40, 'CS2_031', 'PLAY', 1, 'SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  assert.ok(
    events.some((e) => e.type === 'reveal' && e.entityId === 40 && e.cardId === 'CS2_031'),
    '同实体同区但非空 CardID 改变时也要同步新身份',
  );
});

test('parser: standalone CARDTYPE 改变手牌计数后立即发 counts', () => {
  const parser = new PowerLogParser();
  const counts: Extract<PowerEvent, { type: 'counts' }>[] = [];
  parser.onEvent = (event) => {
    if (event.type === 'counts') counts.push(event);
  };
  for (const line of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...fullEntity(61, '', 'HAND', 2, 'INVALID'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(line);
  }
  counts.length = 0;
  parser.handleLine(P('TAG_CHANGE Entity=61 tag=CARDTYPE value=ENCHANTMENT'));
  assert.equal(counts.length, 1);
  assert.equal(counts[0]!.hand[2], 0);
});

test('parser: bracket 隐式补 ZONE/CONTROLLER 后立即发布 counts', () => {
  const parser = new PowerLogParser();
  const counts: Extract<PowerEvent, { type: 'counts' }>[] = [];
  parser.onEvent = (event) => {
    if (event.type === 'counts') counts.push(event);
  };
  for (const line of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
  ]) {
    parser.handleLine(line);
  }
  counts.length = 0;
  parser.handleLine(
    P(
      'SHOW_ENTITY - Updating [entityName=Card id=62 zone=DECK zonePos=1 cardId=CS2_029 player=1] CardID=CS2_029',
    ),
  );
  parser.handleLine(P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'));
  assert.ok(counts.length >= 1);
  assert.equal(counts[counts.length - 1]!.deck[1], 1);
});

/**
 * counts 参考实现：对 debugCountsSnapshot 暴露的原始实体标签做全表重算，
 * 口径与旧版 emitCounts 扫描一致（独立实现，不复用 parser 内部判定，
 * 专用于校验增量缓存与全表扫描恒等）。
 */
function scanCounts(snap: { playerIds: number[]; entities: { tags: Record<string, string> }[] }): {
  hand: Record<number, number>;
  deck: Record<number, number>;
} {
  const hand: Record<number, number> = {};
  const deck: Record<number, number> = {};
  for (const pid of snap.playerIds) {
    hand[pid] = 0;
    deck[pid] = 0;
  }
  for (const e of snap.entities) {
    const zone = e.tags.ZONE;
    if (zone !== 'HAND' && zone !== 'DECK') continue;
    const type = e.tags.CARDTYPE;
    if (type === 'PLAYER' || type === 'GAME' || type === 'ENCHANTMENT') continue;
    const c = parseInt(e.tags.CONTROLLER ?? '0', 10);
    if (!c) continue;
    if (zone === 'HAND') hand[c] = (hand[c] ?? 0) + 1;
    else deck[c] = (deck[c] ?? 0) + 1;
  }
  return { hand, deck };
}

test('counts 增量缓存与全表重算恒等（抽/打出/洗回/换控/变形/战棋 tag/快照/新局）', () => {
  const parser = new PowerLogParser();
  type Counts = { hand: Record<number, number>; deck: Record<number, number> };
  // handleLine 会吞掉回调异常（畸形行防护），断言不能放回调里：
  // 只在事件发出的同步时刻抓取（事件值, 全表重算参考值）对，喂完后统一比对
  const checks: { got: Counts; want: Counts }[] = [];
  parser.onEvent = (e) => {
    if (e.type !== 'counts') return;
    checks.push({
      got: { hand: e.hand, deck: e.deck },
      want: scanCounts(parser.debugCountsSnapshot()),
    });
  };
  const lastGot = (): Counts => checks[checks.length - 1].got;
  const CLOSE = P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION');

  const header = [
    ...gameHeader({ heroEntity: false }),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=Rival#456'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
  ];

  // —— 第一段：建牌库、明抽/暗抽、打出 ——
  for (const l of [
    ...header,
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(22, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(23, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(24, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(33, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(34, '', 'DECK', 2, 'INVALID'),
    // 我明抽（SHOW 定义块内 ZONE 推迟发出）
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    // 对手暗抽（独立 TAG_CHANGE）
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    // 打出
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=Fireball id=20 zone=HAND zonePos=1 cardId=CS2_029 player=1] tag=ZONE value=PLAY ',
    ),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(l);
  }
  assert.deepEqual(
    lastGot(),
    { hand: { 1: 0, 2: 1 }, deck: { 1: 4, 2: 4 } },
    '基础抽牌/打出后的绝对值',
  );

  // —— 第二段：洗回、附魔排除、CARDTYPE 翻转、换控（手牌/牌库）、
  //     变形、HIDE、bracket 隐式补写、CONTROLLER=0、战棋战斗 tag 洪水、快照重放 ——
  for (const l of [
    // 抽 21 再洗回
    P('TAG_CHANGE Entity=21 tag=ZONE value=HAND '),
    P('TAG_CHANGE Entity=21 tag=ZONE value=DECK '),
    // 直接以 ENCHANTMENT 进手牌：不计数
    ...fullEntity(60, 'ENCH1', 'HAND', 2, 'ENCHANTMENT'),
    // 先按未知牌进手牌（计数），后翻转为 ENCHANTMENT（应从计数剔除）
    ...fullEntity(61, '', 'HAND', 2, 'INVALID'),
    CLOSE,
    P('TAG_CHANGE Entity=61 tag=CARDTYPE value=ENCHANTMENT '),
    // 偷手牌：controller 2→1，zone 不变（计数在两个玩家间迁移）
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] tag=CONTROLLER value=1 ',
    ),
    // 洗进我方牌库：SHOW 块内仅换控（DECK 不变）
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_031',
    ),
    P('    tag=CONTROLLER value=1'),
    CLOSE,
    // CHANGE_ENTITY / TRANSFORMING_ENTITY：cardId 与 CARDTYPE/战斗属性更新
    P('CHANGE_ENTITY - Updating Entity=22 CardID=CS2_040'),
    P('    tag=CARDTYPE value=SPELL'),
    CLOSE,
    P('TRANSFORMING_ENTITY - Id=33 CardID=BGX_001'),
    P('    tag=ATK value=5'),
    CLOSE,
    // 抽 23 后被 HIDE 回牌库
    P('TAG_CHANGE Entity=23 tag=ZONE value=HAND '),
    P('HIDE_ENTITY - Entity=23 tag=ZONE value=DECK'),
    // 未定义实体经 bracket 引用隐式补写 ZONE/CONTROLLER（进对手手牌计数）
    P(
      'TAG_CHANGE Entity=[entityName=Mystery id=70 zone=HAND zonePos=2 cardId= player=2] tag=COST value=3 ',
    ),
    // CONTROLLER=0：不计
    ...fullEntity(71, '', 'HAND', 0, 'INVALID'),
    // 战棋战斗 tag 洪水（MINION 在场，不影响计数）
    ...fullEntity(80, 'BGM_001', 'PLAY', 1, 'MINION'),
    ...fullEntity(81, 'BGM_002', 'PLAY', 2, 'MINION'),
    P('TAG_CHANGE Entity=80 tag=ATK value=5 '),
    P('TAG_CHANGE Entity=80 tag=HEALTH value=6 '),
    P('TAG_CHANGE Entity=80 tag=TAUNT value=1 '),
    P('TAG_CHANGE Entity=81 tag=DIVINE_SHIELD value=1 '),
    P('TAG_CHANGE Entity=81 tag=POISONOUS value=1 '),
    P('TAG_CHANGE Entity=81 tag=DAMAGE value=2 '),
    // 快照重放：同 ZONE 对齐（不动计数），异 ZONE 按移动计一次
    ...fullEntity(24, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(24, '', 'HAND', 1, 'INVALID'),
    CLOSE,
  ]) {
    parser.handleLine(l);
  }
  assert.deepEqual(
    lastGot(),
    { hand: { 1: 2, 2: 1 }, deck: { 1: 4, 2: 3 } },
    '换控/变形/HIDE/隐式补写后的绝对值',
  );

  // —— 第三段：结束本局，新局清零重建 ——
  for (const l of [
    P('TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
    ...header,
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029',
    ),
    P('    tag=ZONE value=HAND'),
    CLOSE,
  ]) {
    parser.handleLine(l);
  }
  assert.deepEqual(lastGot(), { hand: { 1: 1, 2: 0 }, deck: { 1: 0, 2: 0 } }, '新局清零后重建');

  // 每次 counts 事件都与全表重算恒等
  assert.ok(checks.length >= 20, `counts 事件数应足够多（实际 ${checks.length}）`);
  for (let i = 0; i < checks.length; i++) {
    assert.deepEqual(checks[i].got, checks[i].want, `第 ${i + 1} 次 counts 与全表重算不一致`);
  }
});

test('parser: TRANSFORMING_ENTITY updates cardId like CHANGE_ENTITY', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...gameHeader({ zonePlay: false, heroEntity: false }),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    ...fullEntity(40, 'CS2_029', 'HAND', 1, 'SPELL'),
    P('TRANSFORMING_ENTITY - Id=40 CardID=CS2_023'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const rev = events.find((e) => e.type === 'reveal' && e.entityId === 40);
  assert.ok(rev && rev.type === 'reveal');
  assert.equal(rev.cardId, 'CS2_023');
});

test('attack: 战棋英雄无 CARDTYPE 时仍按 id 识别为英雄', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...gameHeader({ zonePlay: false, heroEntity: false }),
    P('FULL_ENTITY - Creating ID=10 CardID=TB_BaconShop_HERO_01'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('FULL_ENTITY - Creating ID=11 CardID=TB_BaconShop_HERO_02'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P(
      'BLOCK_START BlockType=ATTACK Entity=[entityName=HeroA id=10 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_01 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=HeroB id=11 zone=PLAY zonePos=0 cardId=TB_BaconShop_HERO_02 player=2] SubOption=-1',
    ),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(l);
  }
  const atk = events.find((e) => e.type === 'attack');
  assert.ok(atk && atk.type === 'attack');
  assert.equal(atk.attackerIsHero, true);
  assert.equal(atk.targetIsHero, true);
});

test('parser: UNKNOWN HUMAN PLAYER 的 CURRENT_PLAYER 认领无名对手', () => {
  const parser = new PowerLogParser();
  const turns: { turn: number; currentPlayerId: number }[] = [];
  parser.onEvent = (e) => {
    if (e.type === 'turn') turns.push({ turn: e.turn, currentPlayerId: e.currentPlayerId });
  };
  for (const l of [
    ...gameHeader({ heroEntity: false }),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
  ]) {
    parser.handleLine(l);
  }
  const last = turns[turns.length - 1];
  assert.ok(last);
  assert.equal(last!.currentPlayerId, 2, '哨兵名应解析到无名非本地玩家，不能滞留我方');
  assert.equal(last!.turn, 2);
});

test('parser: zone 事件透传 deathrattle / reborn / cardType', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('FULL_ENTITY - Creating ID=90 CardID=FP1_007'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=DEATHRATTLE value=1'),
    P('    tag=REBORN value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const zone = events.find((e) => e.type === 'zone' && e.entityId === 90);
  assert.ok(zone && zone.type === 'zone');
  assert.equal(zone.deathrattle, true);
  assert.equal(zone.reborn, true);
  assert.equal(zone.cardType, 'MINION');
});

test('parser: 构筑 PLAY 区随从 ATK/HEALTH/关键词发出，手牌战斗标签仍过滤', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    G('GameType=GT_RANKED'),
    P('FULL_ENTITY - Creating ID=91 CardID=CS2_120'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=ATK value=2'),
    P('    tag=HEALTH value=3'),
    // 真实数值序也不得让构筑手牌的战斗标签在块收尾时泄漏
    P('FULL_ENTITY - Creating ID=92 CardID=CS2_121'),
    P('    tag=ATK value=2'),
    P('    tag=HEALTH value=3'),
    P('    tag=TAUNT value=1'),
    P('    tag=DIVINE_SHIELD value=1'),
    P('    tag=ZONE value=HAND'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const tags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  assert.equal(
    tags.filter((e) => e.entityId === 91 && e.tag === 'ATK' && e.value === 2).length,
    1,
    '构筑场上随从 ATK 应且只应发出一次',
  );
  assert.ok(
    tags.some((e) => e.entityId === 91 && e.tag === 'HEALTH' && e.value === 3),
    '构筑场上随从 HEALTH 发出',
  );
  assert.deepEqual(
    tags.filter((e) => e.entityId === 92),
    [],
    '构筑手牌战斗标签不发，避免洪水',
  );

  parser.handleLine(P('TAG_CHANGE Entity=92 tag=ZONE value=PLAY'));
  const enteredPlay = events.filter(
    (e): e is Extract<PowerEvent, { type: 'entityTag' }> =>
      e.type === 'entityTag' && e.entityId === 92,
  );
  assert.deepEqual(
    enteredPlay.map((e) => [e.tag, e.value]),
    [
      ['ATK', 2],
      ['HEALTH', 3],
      ['TAUNT', 1],
      ['DIVINE_SHIELD', 1],
    ],
    'ZONE 入场时从缓存补构筑场攻/血/关键词',
  );

  parser.handleLine(P('FULL_ENTITY - Creating ID=10 CardID=HERO_08'));
  parser.handleLine(P('    tag=ZONE value=PLAY'));
  parser.handleLine(P('    tag=CONTROLLER value=1'));
  parser.handleLine(P('    tag=CARDTYPE value=HERO'));
  parser.handleLine(P('    tag=ATK value=5'));
  parser.handleLine(P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'));
  const heroAtk = events.filter(
    (e): e is Extract<PowerEvent, { type: 'entityTag' }> =>
      e.type === 'entityTag' && e.entityId === 10 && e.tag === 'ATK',
  );
  assert.equal(heroAtk.length, 1, '构筑 PLAY 英雄 ATK 发出');
  assert.equal(heroAtk[0]?.value, 5);

  parser.handleLine(P('TAG_CHANGE Entity=10 tag=CURRENT_SPELLPOWER value=3'));
  assert.ok(
    events.some(
      (e) =>
        e.type === 'playerTag' &&
        e.playerId === 1 &&
        e.tag === 'CURRENT_SPELLPOWER' &&
        e.value === 3,
    ),
    '英雄实体上的 CURRENT_SPELLPOWER 按 CONTROLLER 发 playerTag',
  );

  parser.handleLine(P('TAG_CHANGE Entity=91 tag=STEALTH value=1'));
  assert.ok(
    events.some(
      (e) => e.type === 'entityTag' && e.entityId === 91 && e.tag === 'STEALTH' && e.value === 1,
    ),
    '构筑场上随从 STEALTH 发出',
  );
});

test('parser: 构筑手牌英雄牌不发 HEALTH/ARMOR/DAMAGE', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...gameHeader(),
    ...rankedGameInfo(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO', { HEALTH: 30, ARMOR: 4, DAMAGE: 9 }),
    ...fullEntity(80, 'ICC_830', 'HAND', 1, 'HERO', { HEALTH: 11, ARMOR: 5, DAMAGE: 0 }),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const tags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  assert.ok(
    tags.some((e) => e.entityId === 10 && e.tag === 'HEALTH' && e.value === 30),
    '场上英雄 HEALTH 发出',
  );
  assert.ok(
    tags.some((e) => e.entityId === 10 && e.tag === 'ARMOR' && e.value === 4),
    '场上英雄 ARMOR 发出',
  );
  assert.deepEqual(
    tags.filter((e) => e.entityId === 80),
    [],
    '手牌英雄牌血甲不发，避免盖掉场上英雄',
  );
});

test('parser: 战棋真实 tag 序中战斗标签早于身份标签，块收尾按最终状态各发一次', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    G('GameType=GT_BATTLEGROUNDS_DUO'),
    // 真实 GameTag 数值序：战斗标签先于 ZONE/CONTROLLER/CARDTYPE
    P('FULL_ENTITY - Creating ID=93 CardID=BGS_001'),
    P('    tag=ATK value=4'),
    P('    tag=HEALTH value=5'),
    P('    tag=TAUNT value=1'),
    P('    tag=DIVINE_SHIELD value=1'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const combat = events.filter(
    (e): e is Extract<PowerEvent, { type: 'entityTag' }> =>
      e.type === 'entityTag' && e.entityId === 93,
  );
  assert.deepEqual(
    combat.map((e) => [e.tag, e.value]),
    [
      ['ATK', 4],
      ['HEALTH', 5],
      ['TAUNT', 1],
      ['DIVINE_SHIELD', 1],
    ],
  );
  assert.ok(combat.every((e) => e.controller === 2 && e.cardType === 'MINION'));
  const zonePlay = events.findIndex(
    (e) => e.type === 'zone' && e.entityId === 93 && e.to === 'PLAY',
  );
  const firstAtk = events.findIndex(
    (e) => e.type === 'entityTag' && e.entityId === 93 && e.tag === 'ATK',
  );
  assert.ok(
    zonePlay >= 0 && firstAtk >= 0 && firstAtk < zonePlay,
    '战斗 tag 必须早于 zone PLAY，否则阵容快照拷白板',
  );
});

test('parser: 克苏恩加成 / 青玉 / 祈求 / 碎片发 playerTag；CONTROLLER 兜底', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...gameHeader({ zonePlay: false, heroEntity: false }),
    P('FULL_ENTITY - Creating ID=10 CardID=HERO_08'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=HERO'),
    P('FULL_ENTITY - Creating ID=50 CardID=OG_280'),
    P('    tag=ZONE value=SETASIDE'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('FULL_ENTITY - Creating ID=60 CardID=CFM_712_t01'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('TAG_CHANGE Entity=2 tag=JADE_GOLEM value=3'),
    P('TAG_CHANGE Entity=60 tag=JADE_GOLEM value=9'),
    P('TAG_CHANGE Entity=10 tag=INVOKE_COUNTER value=2'),
    P('TAG_CHANGE Entity=2 tag=PLAYED_CTHUN_EYE value=1'),
    P('TAG_CHANGE Entity=50 tag=CTHUN_ATTACK_BUFF value=4'),
    P('TAG_CHANGE Entity=50 tag=CTHUN_HEALTH_BUFF value=2'),
    P('TAG_CHANGE Entity=50 tag=TAG_SCRIPT_DATA_NUM_1 value=3'),
  ]) {
    parser.handleLine(l);
  }
  const tags = events.filter((e) => e.type === 'playerTag') as Extract<
    PowerEvent,
    { type: 'playerTag' }
  >[];
  assert.deepEqual(
    tags.map((e) => [e.playerId, e.tag, e.value]),
    [
      [1, 'JADE_GOLEM', 3],
      [1, 'INVOKE_COUNTER', 2],
      [1, 'PLAYED_CTHUN_EYE', 1],
      [1, 'CTHUN_ATTACK_BUFF', 4],
      [1, 'CTHUN_HEALTH_BUFF', 2],
    ],
  );
  assert.equal(
    tags.some((e) => e.tag === 'JADE_GOLEM' && e.value === 9),
    false,
    '青玉魔像随从上的 JADE_GOLEM 不得盖掉玩家计数',
  );
  const script = events.filter(
    (e) => e.type === 'entityTag' && e.tag === 'TAG_SCRIPT_DATA_NUM_1',
  ) as Extract<PowerEvent, { type: 'entityTag' }>[];
  assert.equal(script.length, 1);
  assert.equal(script[0]!.value, 3);
});

test('parser: 灌注/星舰玩家标签；沉默/泰坦 entityTag', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('FULL_ENTITY - Creating ID=40 CardID=TTN_092'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('TAG_CHANGE Entity=2 tag=IMBUES_THIS_GAME value=3'),
    P('TAG_CHANGE Entity=2 tag=STARSHIP_LAUNCH_COST_DISCOUNT value=2'),
    P('TAG_CHANGE Entity=40 tag=SILENCED value=1'),
    P('TAG_CHANGE Entity=40 tag=IMMUNE value=1'),
    P('TAG_CHANGE Entity=40 tag=CANT_ATTACK value=1'),
    P('TAG_CHANGE Entity=40 tag=TITAN_ABILITY_USED_1 value=1'),
    P('TAG_CHANGE Entity=40 tag=TITAN_ABILITY_USED_2 value=1'),
  ]) {
    parser.handleLine(l);
  }
  const player = events.filter((e) => e.type === 'playerTag') as Extract<
    PowerEvent,
    { type: 'playerTag' }
  >[];
  assert.deepEqual(
    player.map((e) => [e.tag, e.value]),
    [
      ['IMBUES_THIS_GAME', 3],
      ['STARSHIP_LAUNCH_COST_DISCOUNT', 2],
    ],
  );
  const tags = events.filter((e) => e.type === 'entityTag') as Extract<
    PowerEvent,
    { type: 'entityTag' }
  >[];
  assert.ok(tags.some((e) => e.tag === 'SILENCED' && e.value === 1));
  assert.ok(tags.some((e) => e.tag === 'IMMUNE' && e.value === 1));
  assert.ok(tags.some((e) => e.tag === 'CANT_ATTACK' && e.value === 1));
  assert.ok(tags.some((e) => e.tag === 'TITAN_ABILITY_USED_1' && e.value === 1));
});

test('parser: 玩家实体 CORPSES / CURRENT_EXCAVATE_TIER / MAXRESOURCES 发 playerTag', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...gameHeader({ zonePlay: false, heroEntity: false }),
    P('TAG_CHANGE Entity=2 tag=CORPSES value=5'),
    P('TAG_CHANGE Entity=2 tag=CURRENT_EXCAVATE_TIER value=2'),
    P('TAG_CHANGE Entity=2 tag=NUM_TIMES_HERO_POWER_USED_THIS_GAME value=3'),
    P('TAG_CHANGE Entity=3 tag=MAXRESOURCES value=10'),
  ]) {
    parser.handleLine(l);
  }
  const tags = events.filter((e) => e.type === 'playerTag');
  assert.deepEqual(
    tags.map((e) => (e.type === 'playerTag' ? [e.playerId, e.tag, e.value] : [])),
    [
      [1, 'CORPSES', 5],
      [1, 'CURRENT_EXCAVATE_TIER', 2],
      [1, 'NUM_TIMES_HERO_POWER_USED_THIS_GAME', 3],
      [2, 'MAXRESOURCES', 10],
    ],
  );
});

test('parser: RESOURCES / BACON 金币与血宝石发 playerTag；ATTACHED 发 entityTag', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    G('PlayerID=1, PlayerName=Me#123'),
    P('TAG_CHANGE Entity=2 tag=RESOURCES value=7'),
    P('TAG_CHANGE Entity=2 tag=RESOURCES_USED value=2'),
    P('TAG_CHANGE Entity=2 tag=CURRENT_SPELLPOWER value=1'),
    P('TAG_CHANGE Entity=2 tag=BACON_NUM_GOLD_NEXT_TURN value=8'),
    P('FULL_ENTITY - Creating ID=80 CardID=EX1_009e'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=ENCHANTMENT'),
    P('    tag=ATTACHED value=40'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ]) {
    parser.handleLine(l);
  }
  const names = events.filter((e) => e.type === 'playerName');
  assert.equal(names.length, 1);
  assert.equal(names[0] && names[0].type === 'playerName' ? names[0].name : '', 'Me#123');
  const tags = events.filter((e) => e.type === 'playerTag') as Extract<
    PowerEvent,
    { type: 'playerTag' }
  >[];
  assert.ok(tags.some((e) => e.tag === 'RESOURCES' && e.value === 7));
  assert.ok(tags.some((e) => e.tag === 'RESOURCES_USED' && e.value === 2));
  assert.ok(tags.some((e) => e.tag === 'CURRENT_SPELLPOWER' && e.value === 1));
  assert.ok(tags.some((e) => e.tag === 'BACON_NUM_GOLD_NEXT_TURN' && e.value === 8));
  const attached = events.filter(
    (e): e is Extract<PowerEvent, { type: 'entityTag' }> =>
      e.type === 'entityTag' && e.tag === 'ATTACHED',
  );
  assert.ok(
    attached.some((e) => e.entityId === 80 && e.value === 40 && e.cardType === 'ENCHANTMENT'),
  );
});

test('parser: GameEntity BACON_SUBSET_* 发 entityTag', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('TAG_CHANGE Entity=GameEntity tag=BACON_SUBSET_MURLOC value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ]) {
    parser.handleLine(l);
  }
  const subset = events.filter(
    (e): e is Extract<PowerEvent, { type: 'entityTag' }> =>
      e.type === 'entityTag' && e.tag === 'BACON_SUBSET_MURLOC',
  );
  assert.ok(subset.some((e) => e.entityId === 1 && e.value === 1));
});

test('parser: PLAY 块内 ZONE 先于独立 DORMANT，嵌套 TRIGGER 不提前发出', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    ...fullEntity(40, 'CS2_120', 'HAND', 1, 'MINION'),
    P(
      'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=40 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
    ),
    P(
      'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
    ),
    P('BLOCK_START BlockType=TRIGGER Entity=1 EffectCardId= EffectIndex=0 Target=0 SubOption=-1'),
    P('BLOCK_END'),
    P(
      'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=DORMANT value=1 ',
    ),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(l);
  }
  const playZones = events.filter((e) => e.type === 'zone' && e.entityId === 40 && e.to === 'PLAY');
  assert.equal(playZones.length, 1, '嵌套 TRIGGER 的 BLOCK_END 不得提前发出 PLAY 入场');
  const z = playZones[0];
  assert.ok(z && z.type === 'zone');
  assert.equal(z.from, 'HAND');
  assert.equal(z.dormant, true, 'PLAY 块收尾前赶到的 DORMANT 必须赶上 zone 事件');
  assert.equal(z.beingPlayed, true);
});

test('parser: 定义块内 ZONE 先于 DORMANT，closePending 仍带 dormant', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('FULL_ENTITY - Creating ID=40 CardID=CS2_120'),
    P('    tag=ZONE value=PLAY'),
    P('    tag=CONTROLLER value=1'),
    P('    tag=CARDTYPE value=MINION'),
    P('    tag=DORMANT value=1'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
  ]) {
    parser.handleLine(l);
  }
  const z = events.find((e) => e.type === 'zone' && e.entityId === 40);
  assert.ok(z && z.type === 'zone');
  assert.equal(z.from, 'CREATED');
  assert.equal(z.to, 'PLAY');
  assert.equal(z.dormant, true, '起始休眠标签在同一 FULL_ENTITY 块内，推迟发出后必须带上');
});

// ---- 伤害语义事件（damage）：DAMAGE 标签增量 + 攻击块归因 ----

/** 伤害事件测试用构筑对局头：双方英雄 + 我方随从 40 + 对方随从 60（不含对局结束） */
function damageFixtureLines(gameType = 'GT_RANKED'): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
    ...fullEntity(60, 'CS2_121', 'PLAY', 2, 'MINION'),
    G(`GameType=${gameType}`),
    G('FormatType=FT_STANDARD'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function damageEventsOf(events: PowerEvent[]): Extract<PowerEvent, { type: 'damage' }>[] {
  return events.filter((e): e is Extract<PowerEvent, { type: 'damage' }> => e.type === 'damage');
}

/** 我方随从 40 攻击对方英雄 11 的攻击块（dmgLines 在块内） */
function attackHeroBlock(dmgLines: string[]): string[] {
  return [
    P(
      'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=敌方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_01 player=2] SubOption=-1',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=PROPOSED_ATTACKER value=40'),
    P('TAG_CHANGE Entity=GameEntity tag=PROPOSED_DEFENDER value=11'),
    ...dmgLines,
    P('BLOCK_END'),
  ];
}

test('parser: damage 事件——攻击块内英雄伤害带归因，累计标签取增量，治疗不发', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...damageFixtureLines(),
    ...attackHeroBlock([
      P('TAG_CHANGE Entity=11 tag=LAST_AFFECTED_BY value=40'),
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=6'),
    ]),
    // 第二次攻击：DAMAGE 6→8，事件只报增量 2
    ...attackHeroBlock([P('TAG_CHANGE Entity=11 tag=DAMAGE value=8')]),
    // 治疗（8→5）不是伤害
    P('TAG_CHANGE Entity=11 tag=DAMAGE value=5'),
  ]) {
    parser.handleLine(l);
  }
  const dmg = damageEventsOf(events);
  assert.deepEqual(
    dmg.map((d) => [
      d.entityId,
      d.amount,
      d.isHero,
      d.attackerEntityId,
      d.attackerController,
      d.attackerIsMinion,
    ]),
    [
      [11, 6, true, 40, 1, true],
      [11, 2, true, 40, 1, true],
    ],
  );
  assert.ok(dmg.every((d) => d.controller === 2));
});

test('parser: damage 事件——嵌套子块/非目标/LAST_AFFECTED_BY 矛盾时不归因或不发', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...damageFixtureLines(),
    // 攻击英雄的块内：嵌套 TRIGGER 子块里英雄再受伤（如反伤类效果）→ 不是本次挥击，不得归因
    ...attackHeroBlock([
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=3'),
      P(
        'BLOCK_START BlockType=TRIGGER Entity=[entityName=某效果 id=90 zone=PLAY zonePos=0 cardId=XX_000 player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=4'),
      // 子块内对非目标随从的伤害（如溅射）：随从无归因则不发事件
      P('TAG_CHANGE Entity=60 tag=DAMAGE value=2'),
      P('BLOCK_END'),
    ]),
    // 攻击随从 60 但受击者 LAST_AFFECTED_BY 指向他人 → 放弃归因 → 随从不发事件
    P(
      'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=敌方随从 id=60 zone=PLAY zonePos=1 cardId=CS2_121 player=2] SubOption=-1',
    ),
    P('TAG_CHANGE Entity=60 tag=LAST_AFFECTED_BY value=99'),
    P('TAG_CHANGE Entity=60 tag=DAMAGE value=5'),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(l);
  }
  const dmg = damageEventsOf(events);
  assert.deepEqual(
    dmg.map((d) => [d.entityId, d.amount, d.attackerEntityId ?? null]),
    [
      [11, 3, 40], // 挥击本体：归因
      [11, 1, null], // 嵌套子块：英雄照发但不归因
    ],
    '随从的非归因伤害（溅射/矛盾归因）不得发事件',
  );
});

test('parser: damage 事件——PROPOSED_DEFENDER 重定向跟随；英雄攻击者标记非随从', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...damageFixtureLines(),
    // 宣告攻击英雄 11，块内被重定向到随从 60（如崇高牺牲类换目标但未揭示的形态）
    ...attackHeroBlock([
      P('TAG_CHANGE Entity=GameEntity tag=PROPOSED_DEFENDER value=60'),
      P('TAG_CHANGE Entity=60 tag=DAMAGE value=4'),
    ]),
    // 我方英雄（武器）攻击随从 60：归因存在但 attackerIsMinion=false
    P(
      'BLOCK_START BlockType=ATTACK Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=HERO_08 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=敌方随从 id=60 zone=PLAY zonePos=1 cardId=CS2_121 player=2] SubOption=-1',
    ),
    P('TAG_CHANGE Entity=60 tag=DAMAGE value=7'),
    P('BLOCK_END'),
  ]) {
    parser.handleLine(l);
  }
  const dmg = damageEventsOf(events);
  assert.deepEqual(
    dmg.map((d) => [d.entityId, d.amount, d.attackerEntityId, d.attackerIsMinion]),
    [
      [60, 4, 40, true], // 重定向后随从伤害仍可归因到攻击者
      [60, 3, 10, false], // 英雄攻击者：CARDTYPE=HERO → 明确非随从
    ],
  );
});

test('parser: damage 事件——定义块（重连快照）静默，其后按新基线取增量；战棋不发', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...damageFixtureLines(),
    // 重连快照式 FULL_ENTITY Updating：DAMAGE=10 不得伪造成伤害事件
    P(
      'FULL_ENTITY - Updating [entityName=敌方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_01 player=2] CardID=HERO_01',
    ),
    P('    tag=DAMAGE value=10'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    // 快照后的独立 TAG_CHANGE：按快照基线 10 取增量
    P('TAG_CHANGE Entity=11 tag=DAMAGE value=13'),
  ]) {
    parser.handleLine(l);
  }
  const dmg = damageEventsOf(events);
  assert.deepEqual(
    dmg.map((d) => [d.entityId, d.amount, d.attackerEntityId ?? null]),
    [[11, 3, null]],
    '定义块内 DAMAGE 静默；仅块外增量发事件',
  );

  // 战棋：同样的英雄 DAMAGE 变化不发 damage 事件（战斗伤害洪水，奥秘助手仅构筑）
  const bgParser = new PowerLogParser();
  const bgEvents: PowerEvent[] = [];
  bgParser.onEvent = (e) => bgEvents.push(e);
  for (const l of [
    ...damageFixtureLines('GT_BATTLEGROUNDS'),
    P('TAG_CHANGE Entity=11 tag=DAMAGE value=6'),
  ]) {
    bgParser.handleLine(l);
  }
  assert.equal(damageEventsOf(bgEvents).length, 0);
});

test('parser: damage 事件——护甲吸收（仅 ARMOR 减少）不发事件（宁可低估）', () => {
  const { parser, events } = newParserHarness();
  for (const l of [
    ...damageFixtureLines(),
    P('TAG_CHANGE Entity=11 tag=ARMOR value=5'),
    // 3 点伤害全被护甲吸收：只有 ARMOR 5→2，无 DAMAGE 增量
    ...attackHeroBlock([P('TAG_CHANGE Entity=11 tag=ARMOR value=2')]),
  ]) {
    parser.handleLine(l);
  }
  assert.equal(damageEventsOf(events).length, 0);
});

test('secrets: 清算 CS3_016 伤害阈值条件（MINION_DEALT_DAMAGE）+ 回合闸 + 归一化', () => {
  // 正例：单次 ≥3 且我方回合
  assert.ok(
    secretsEliminatedBy('MINION_DEALT_DAMAGE', {
      minionDamageDealt: 3,
      isActorTurn: true,
    }).includes('CS3_016'),
  );
  // 反例：<3 / 伤害量未知 / 对手回合（Hysteria 式强迫攻击）/ 回合未知
  assert.ok(
    !secretsEliminatedBy('MINION_DEALT_DAMAGE', {
      minionDamageDealt: 2,
      isActorTurn: true,
    }).includes('CS3_016'),
  );
  assert.ok(!secretsEliminatedBy('MINION_DEALT_DAMAGE', { isActorTurn: true }).includes('CS3_016'));
  assert.ok(
    !secretsEliminatedBy('MINION_DEALT_DAMAGE', {
      minionDamageDealt: 5,
      isActorTurn: false,
    }).includes('CS3_016'),
  );
  assert.ok(
    !secretsEliminatedBy('MINION_DEALT_DAMAGE', { minionDamageDealt: 5 }).includes('CS3_016'),
  );
  // 攻击维度依旧不排除清算（伤害才是它的触发维度，L358 既有断言的补充）
  assert.ok(
    !secretsEliminatedBy('ATTACK_HERO_BY_MINION', { isActorTurn: true }).includes('CS3_016'),
  );
  // 核心系列复刻归一化
  assert.equal(normalizeSecretId('CORE_CS3_016'), 'CS3_016');
});

test('L-01 好友局：本地 PlayerID=2 且双方真名同批打印 → 调度期揭示冲突，胜负按证据方且不记战绩', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  const recorded: unknown[] = [];
  tracker.onMatch = (m) => recorded.push(m);
  const events: PowerEvent[] = [];
  const orig = tracker.power.onEvent;
  tracker.power.onEvent = (e) => {
    events.push(e);
    orig(e);
  };
  // 真实情形：Alice(1) 胜 Bob(2) 负，而"我"是 Bob——旧实现按先命名者当本地 → 记成 WON（反转）
  tracker.feedPower(bothNamedGameLines('GT_VS_FRIEND', 2), false);
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver');
  assert.equal(over.localResolved, false, '交叉校验冲突：宁可不记');
  assert.equal(over.result, 'LOST', '结果按调度期揭示证据方（Bob）给出，不再反转');
  assert.equal(over.myName, 'Bob#222');
  assert.equal(over.oppName, 'Alice#111');
  assert.equal(recorded.length, 0, '冲突局不得写入战绩');
  assert.equal(tracker.gameVM().result, 'LOST', '记牌 UI 仍显示正确胜负');
});

test('L-01 天梯局（对手 UNKNOWN）与战棋（全员有名）不做交叉校验，行为不变', () => {
  // 天梯：对手 UNKNOWN，本地唯一有名 → 可记
  const ranked = newParserHarness();
  for (const line of fixtureLines()) ranked.parser.handleLine(line);
  const overR = ranked.events.find((e) => e.type === 'gameOver');
  assert.ok(overR && overR.type === 'gameOver');
  assert.equal(overR.localResolved, true);
  assert.equal(overR.result, 'WON');

  // 战棋：所有玩家都有名，且没有"只揭示本地手牌"语义；即使出现他人手牌揭示也不判冲突
  const bg = newParserHarness();
  for (const line of [
    ...bgGameHeader({ players: 3 }),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    G('PlayerID=3, PlayerName=RivalB#2'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=BG_XXX',
    ),
    P('    tag=ZONE value=HAND'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ]) {
    bg.parser.handleLine(line);
  }
  const overB = bg.events.find((e) => e.type === 'gameOver');
  assert.ok(overB && overB.type === 'gameOver');
  assert.equal(overB.localResolved, true, '战棋不参与交叉校验');
  assert.equal(overB.myName, 'Me#123');
});

test('L-03 PLAYING → CONCEDED 覆盖非终局态：日志止于投降时结果仍可判', () => {
  const conceded = (who: 'me' | 'opp') => [
    ...gameHeader(),
    ...rankedGameInfo({ oppName: 'Rival#456' }),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=PLAYING '),
    P('TAG_CHANGE Entity=Rival#456 tag=PLAYSTATE value=PLAYING '),
    ...mulliganToTurn1(),
    P(`TAG_CHANGE Entity=${who === 'me' ? 'Me#123' : 'Rival#456'} tag=PLAYSTATE value=CONCEDED `),
    // 没有后续 LOST/WON：客户端在投降后立刻退出的日志形态
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ];
  const mine = newParserHarness();
  for (const line of conceded('me')) mine.parser.handleLine(line);
  const overMine = mine.events.find((e) => e.type === 'gameOver');
  assert.ok(overMine && overMine.type === 'gameOver');
  assert.equal(overMine.result, 'LOST', '我方投降 = 负');

  const theirs = newParserHarness();
  for (const line of conceded('opp')) theirs.parser.handleLine(line);
  const overTheirs = theirs.events.find((e) => e.type === 'gameOver');
  assert.ok(overTheirs && overTheirs.type === 'gameOver');
  assert.equal(overTheirs.result, 'WON', '对手投降 = 胜');

  // 终局态之后的 CONCEDED 不得覆盖（WON 先到、CONCEDED 后到仍为 WON）
  const late = newParserHarness();
  for (const line of [
    ...gameHeader(),
    ...rankedGameInfo({ oppName: 'Rival#456' }),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON '),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=CONCEDED '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ]) {
    late.parser.handleLine(line);
  }
  const overLate = late.events.find((e) => e.type === 'gameOver');
  assert.ok(overLate && overLate.type === 'gameOver');
  assert.equal(overLate.result, 'WON');
});

test('L-13 parser: 带 UTF-8 BOM 的首行不被行首锚定丢掉', () => {
  const { parser, events } = newParserHarness();
  parser.handleLine('\uFEFF' + P('CREATE_GAME'));
  assert.ok(
    events.some((e) => e.type === 'gameStart'),
    'BOM 首行 CREATE_GAME 仍解析',
  );
});

test('P3 parser: onEvent 下游抛错逐事件隔离——同一行其余事件照常派发', () => {
  // `PlayerID=1, PlayerName=...` 一行会连发 playerName + localPlayer。
  // 旧实现里 handleLine 的 try/catch 会把整条下游派发一并吞掉：第一个消费者抛错，
  // 同一行后面的 localPlayer 就永远发不出去（解析器状态却已经改了）。
  const parser = new PowerLogParser();
  let perLine: string[] = [];
  const byLine: string[][] = [];
  parser.onEvent = (ev) => {
    perLine.push(ev.type);
    if (ev.type === 'playerName') throw new Error('consumer boom');
  };
  for (const line of [...gameHeader(), ...rankedGameInfo()]) {
    perLine = [];
    parser.handleLine(line);
    byLine.push(perLine);
  }
  const nameLine = byLine.find((types) => types.includes('playerName'));
  assert.ok(nameLine, '前置：确有一行发出 playerName');
  assert.deepEqual(
    nameLine,
    ['playerName', 'localPlayer'],
    '同一行里排在抛错事件之后的派发不得被连带吞掉',
  );
});

test('P3 parser: 下游派发异常第 1 次就经 parseErrorReport 透出，新局清零', () => {
  const parser = new PowerLogParser();
  let n = 0;
  parser.onEvent = () => {
    n++;
    throw new Error(`downstream boom ${n}`);
  };
  for (const line of gameHeader()) parser.handleLine(line);
  const first = parser.parseErrorReport();
  assert.ok(first, '下游消费者抛异常从来不是正常日志形态，不套用畸形行的 <10 次阈值');
  assert.match(first.last, /event dispatch failed/);
  assert.match(first.last, /downstream boom/);
  for (let i = 0; i < PARSE_ERROR_ALERT_THRESHOLD + 1; i++) {
    parser.handleLine(P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${i + 1}`));
  }
  const report = parser.parseErrorReport();
  assert.ok(report);
  assert.ok(report.count >= PARSE_ERROR_ALERT_THRESHOLD);
  assert.match(report.last, /downstream boom/);
  // 新局清零（CREATE_GAME 自身的 gameStart 回调也抛，只算 1 次，但已达「第 1 次即透出」）。
  // 新局 / 重连的判定要看 CREATE_GAME 之后的 GameEntity 头部，因此必须把块喂完（L2）。
  parser.handleLine(P('CREATE_GAME'));
  parser.handleLine(P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'));
  const afterReset = parser.parseErrorReport();
  assert.ok(afterReset);
  assert.equal(afterReset.count, 1, '计数必须随新局清零后重新起算');
});

test('L-20 parser: 无下游异常时畸形行计数仍按阈值透出（正常日志偶发不打扰）', () => {
  const parser = new PowerLogParser();
  parser.onEvent = () => {};
  for (const line of gameHeader()) parser.handleLine(line);
  assert.equal(parser.parseErrorReport(), undefined, '没有异常就不该有报告');
});

test('L-07 parser: 终态实体在软上限之上按回合宽限回收；栈内 / 定义块引用的不回收', () => {
  const { parser } = newParserHarness();
  for (const line of [...gameHeader(), ...rankedGameInfo()]) parser.handleLine(line);
  // 3100 个随从入场后立即死亡（GRAVEYARD）
  const total = 3100;
  for (let i = 0; i < total; i++) {
    const id = 100 + i;
    for (const line of fullEntity(id, 'CS2_182', 'PLAY', 1, 'MINION')) parser.handleLine(line);
    parser.handleLine(
      P(
        `TAG_CHANGE Entity=[entityName=X id=${id} zone=PLAY zonePos=1 cardId=CS2_182 player=1] tag=ZONE value=GRAVEYARD`,
      ),
    );
  }
  parser.handleLine(P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'));
  parser.handleLine(
    P('BLOCK_START BlockType=POWER Entity=GameEntity EffectCardId= EffectIndex=-1 Target=0'),
  );
  parser.handleLine(P('BLOCK_END'));
  assert.ok(parser.debugStats().entities > total, '宽限期内不回收');
  // 跨过两个回合后才回收，且只在顶层 BLOCK_END（嵌套块结束时不动实体表）
  parser.handleLine(P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'));
  parser.handleLine(
    P('BLOCK_START BlockType=TRIGGER Entity=GameEntity EffectCardId= EffectIndex=-1 Target=0'),
  );
  parser.handleLine(
    P('BLOCK_START BlockType=POWER Entity=GameEntity EffectCardId= EffectIndex=-1 Target=0'),
  );
  parser.handleLine(P('BLOCK_END'));
  assert.ok(parser.debugStats().entities > total, '非顶层 BLOCK_END 不回收');
  parser.handleLine(P('BLOCK_END'));
  const after = parser.debugStats().entities;
  assert.ok(after < 100, `终态实体应被回收，剩余 ${after}`);
  // 玩家 / GameEntity / 英雄仍在
  assert.ok(after >= 3);
  // 被回收的 id 再被 [ ] 引用时按引用重建，不抛错；活着的实体不受影响
  parser.handleLine(
    P(
      'TAG_CHANGE Entity=[entityName=X id=100 zone=GRAVEYARD zonePos=0 cardId=CS2_182 player=1] tag=ZONE value=REMOVEDFROMGAME',
    ),
  );
  assert.equal(parser.debugStats().entities, after + 1);
});

test('L-12 parser: counts 值未变不重发；L-14 gameMeta 只在变化时发', () => {
  const { parser, events } = newParserHarness();
  for (const line of [...gameHeader(), ...rankedGameInfo()]) parser.handleLine(line);
  const metas = events.filter((e) => e.type === 'gameMeta');
  // BuildNumber / GameType / FormatType / ScenarioID 各一次；两条 PlayerName 行不再重发
  assert.equal(metas.length, 4);
  const before = events.filter((e) => e.type === 'counts').length;
  // 战斗标签 / 无关标签变化不触发 counts；同一实体 CONTROLLER 重复写同值也不发
  parser.handleLine(P('TAG_CHANGE Entity=10 tag=ARMOR value=5'));
  parser.handleLine(P('TAG_CHANGE Entity=10 tag=CONTROLLER value=1'));
  assert.equal(events.filter((e) => e.type === 'counts').length, before);
  // 真正的牌库 / 手牌变化仍发（定义块在下一行到达时收尾）
  for (const line of fullEntity(40, '', 'DECK', 1, 'INVALID')) parser.handleLine(line);
  parser.handleLine(P('TAG_CHANGE Entity=10 tag=ARMOR value=6'));
  assert.equal(events.filter((e) => e.type === 'counts').length, before + 1);
  parser.handleLine(P('TAG_CHANGE Entity=40 tag=ZONE value=HAND'));
  assert.equal(events.filter((e) => e.type === 'counts').length, before + 2);
  const last = events[events.length - 1];
  assert.ok(last.type === 'counts' && last.hand[1] === 1 && last.deck[1] === 0);
});

test('L-21 parser: 战棋 gameOver.oppName 只认 NEXT_OPPONENT_PLAYER_ID 指向的玩家，缺失则不写', () => {
  const lobby = [
    ...bgGameHeader({ players: 4 }),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    G('PlayerID=3, PlayerName=RivalB#2'),
    G('PlayerID=4, PlayerName=RivalC#3'),
  ];
  const withOpp = newParserHarness();
  for (const line of [
    ...lobby,
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=3'),
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ]) {
    withOpp.parser.handleLine(line);
  }
  const over1 = withOpp.events.find((e) => e.type === 'gameOver');
  assert.ok(over1 && over1.type === 'gameOver');
  assert.equal(over1.oppName, 'RivalB#2', '交手对手而非"最后一个有名者"');

  const noOpp = newParserHarness();
  for (const line of [
    ...lobby,
    P('TAG_CHANGE Entity=2 tag=PLAYSTATE value=LOST '),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE'),
  ]) {
    noOpp.parser.handleLine(line);
  }
  const over2 = noOpp.events.find((e) => e.type === 'gameOver');
  assert.ok(over2 && over2.type === 'gameOver');
  assert.equal(over2.oppName, undefined, '无交手信息不写无关 BattleTag');
});

test('L-18 parser: 战棋定义块入场不重复补发缓存战斗标签（两条补发路径门禁一致）', () => {
  const { parser, events } = newParserHarness();
  for (const line of [
    ...bgGameHeader(),
    G('GameType=GT_BATTLEGROUNDS'),
    G('PlayerID=1, PlayerName=Me#123'),
    // 手牌期 ATK 已发出（战棋任意区都发）
    ...fullEntity(50, 'BG_MINION', 'HAND', 1, 'MINION', { ATK: 3 }),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'), // 收尾定义块
  ]) {
    parser.handleLine(line);
  }
  const before = events.filter(
    (e) => e.type === 'entityTag' && e.entityId === 50 && e.tag === 'ATK',
  ).length;
  assert.equal(before, 1);
  // 定义块内换区入场（SHOW_ENTITY 带 ZONE=PLAY，无 ATK 行）
  parser.handleLine(P('SHOW_ENTITY - Updating Entity=50 CardID=BG_MINION'));
  parser.handleLine(P('    tag=ZONE value=PLAY'));
  parser.handleLine(P('BLOCK_END'));
  const after = events.filter(
    (e) => e.type === 'entityTag' && e.entityId === 50 && e.tag === 'ATK',
  ).length;
  assert.equal(after, before, '战棋不走"入场补发缓存"路径');
});

test('E-13 夹具时间戳参数：gameStart / gameOver 的 logTime 取自行内时间', () => {
  const { parser, events } = newParserHarness();
  for (const line of [
    P('CREATE_GAME', '21:05:00.1234567'),
    P('    GameEntity EntityID=1', '21:05:00.1234567'),
    P('        tag=CARDTYPE value=GAME', '21:05:00.1234567'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]', '21:05:00.1234567'),
    P('        tag=CARDTYPE value=PLAYER', '21:05:00.1234567'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]', '21:05:00.1234567'),
    P('        tag=CARDTYPE value=PLAYER', '21:05:00.1234567'),
    ...rankedGameInfo(),
    P('TAG_CHANGE Entity=Me#123 tag=PLAYSTATE value=WON ', '21:17:42.0000000'),
    P('TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE', '21:17:42.0000000'),
  ]) {
    parser.handleLine(line);
  }
  const start = events.find((e) => e.type === 'gameStart');
  const over = events.find((e) => e.type === 'gameOver');
  assert.ok(start && start.type === 'gameStart' && over && over.type === 'gameOver');
  assert.equal(start.logTime, '21:05:00.1234567');
  assert.equal(over.logTime, '21:17:42.0000000');
  assert.equal(L('x'), 'D 10:00:00.0000000 x', '缺省时间戳不变');
});

test('L-19 parser: 块栈有深度上限；发现候选快照不再逐条重建候选对象且互不别名', () => {
  const { parser, events } = newParserHarness();
  for (const line of [...gameHeader(), ...rankedGameInfo()]) parser.handleLine(line);

  // 损坏日志漏 BLOCK_END：栈不得无界增长（丢最老的帧，栈顶语义不变）
  for (let i = 0; i < 200; i++) {
    parser.handleLine(
      P('BLOCK_START BlockType=POWER Entity=GameEntity EffectCardId= EffectIndex=-1 Target=0'),
    );
  }
  const depth = parser.debugStats().playStack;
  assert.ok(depth > 0 && depth <= 64, `块栈深度应被钳到上限，实测 ${depth}`);
  for (let i = 0; i < 200; i++) parser.handleLine(P('BLOCK_END'));
  assert.equal(parser.debugStats().playStack, 0, '多余的 BLOCK_END 不把栈弹成负数');

  // 发现：每到一条候选就发一次快照（悬浮层需要边流边显示），但快照之间不得共享数组
  const choices = (i: number) =>
    L(
      `GameState.DebugPrintEntityChoices() -   Entities[${i}]=[entityName=C${i} id=${60 + i} zone=SETASIDE zonePos=0 cardId=CS2_0${29 + i} player=1]`,
    );
  parser.handleLine(
    L(
      'GameState.DebugPrintEntityChoices() - id=7 Player=Me#123 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1',
    ),
  );
  for (let i = 0; i < 3; i++) parser.handleLine(choices(i));
  const snaps = events.filter((e) => e.type === 'discover');
  assert.deepEqual(
    snaps.map((e) => (e.type === 'discover' ? e.cards.length : -1)),
    [1, 2, 3],
  );
  const first = snaps[0];
  const last = snaps[2];
  assert.ok(first.type === 'discover' && last.type === 'discover');
  assert.notEqual(first.cards, last.cards, '每次快照是独立数组');
  assert.equal(first.cards.length, 1, '先发出的快照不被后续候选改写');
  assert.equal(last.cards[0].cardId, first.cards[0].cardId);
});

test('L-11 parser: 行前缀时间一次捕获（RE_LINE 直接给出 logTime）；畸形前缀整行丢弃', () => {
  const { parser, events } = newParserHarness();
  parser.handleLine(P('CREATE_GAME', '08:01:02.0304050'));
  const start = events.find((e) => e.type === 'gameStart');
  assert.ok(start && start.type === 'gameStart');
  assert.equal(start.logTime, '08:01:02.0304050', 'logTime 取自行前缀而非缺省夹具时间');

  // W / E / I 级别同样解析，logTime 同样只来自前缀
  const h = newParserHarness();
  for (const line of [...gameHeader(), ...rankedGameInfo()]) h.parser.handleLine(line);
  h.parser.handleLine(
    'W 08:01:03.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE',
  );
  const over = h.events.find((e) => e.type === 'gameOver');
  assert.ok(over && over.type === 'gameOver', 'W 级别行照常解析');
  assert.equal(over.logTime, '08:01:03.0000000');

  // 无级别 / 非法级别前缀的行不进任何分支（CREATE_GAME 会开新局，能明确观察到）
  const n = events.length;
  parser.handleLine('GameState.DebugPrintPower() - CREATE_GAME');
  parser.handleLine('X 08:01:04.0000000 GameState.DebugPrintPower() - CREATE_GAME');
  assert.equal(events.length, n, '畸形前缀整行丢弃');
});
