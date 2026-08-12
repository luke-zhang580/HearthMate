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

  const tags = events.filter((e) => e.type === 'entityTag') as Extract<PowerEvent, { type: 'entityTag' }>[];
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

test('parser: ranked game still filters MINION combat entityTags', () => {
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
  ]) {
    parser.handleLine(line);
  }
  const combatTags = events.filter(
    (e) => e.type === 'entityTag' && (e.tag === 'HEALTH' || e.tag === 'ATK'),
  );
  assert.equal(combatTags.length, 0, 'ranked MINION combat tags must not emit');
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
