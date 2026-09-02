import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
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

/** 战棋开局：我方 + 一名对手英雄 */
function bgHeader(): string[] {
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
    ...fullEntity(10, 'TB_BaconShop_HERO_01', 'PLAY', 1, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 0,
    }),
    ...fullEntity(11, 'TB_BaconShop_HERO_02', 'PLAY', 2, 'HERO', {
      HEALTH: 40,
      ARMOR: 0,
      DAMAGE: 0,
    }),
    G('BuildNumber=244584'),
    G('GameType=GT_BATTLEGROUNDS'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=3459'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=RivalA#1'),
    P('TAG_CHANGE Entity=2 tag=PLAYER_TECH_LEVEL value=1 '),
    P('TAG_CHANGE Entity=3 tag=PLAYER_TECH_LEVEL value=1 '),
    P('TAG_CHANGE Entity=2 tag=NEXT_OPPONENT_PLAYER_ID value=2 '),
  ];
}

/**
 * 一轮战斗：我方招募结束 → 对手随从入场 → 我方回合再开始。
 * turnN 为战斗所在 TURN；myMinionIds / oppMinionIds 为实体与卡牌。
 */
function combatRound(
  turnN: number,
  myMinions: { id: number; cardId: string }[],
  oppMinions: { id: number; cardId: string }[],
  opts: { placeMyMinions?: boolean } = {},
): string[] {
  const lines: string[] = [];
  // 招募阶段：我方随从在场（可选，仅首轮需要放入）
  if (opts.placeMyMinions !== false) {
    for (const m of myMinions) {
      lines.push(...fullEntity(m.id, m.cardId, 'PLAY', 1, 'MINION'));
    }
  }
  // 我方回合进行中
  lines.push(P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turnN}`));
  lines.push(P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'));
  // 我方回合结束 → 战斗
  lines.push(P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'));
  lines.push(P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'));
  for (const m of oppMinions) {
    lines.push(...fullEntity(m.id, m.cardId, 'PLAY', 2, 'MINION'));
  }
  // 关闭 pending FULL_ENTITY，发出 CREATED→PLAY
  lines.push(P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'));
  // 战斗结束，我方回合再开始 → commit 快照
  lines.push(P(`TAG_CHANGE Entity=GameEntity tag=TURN value=${turnN + 1}`));
  lines.push(P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'));
  lines.push(P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'));
  return lines;
}

test('tracker: boards accumulate across combats; same-turn overwrite; myCombatBoard', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  const lines = [
    ...bgHeader(),
    // 第 1 轮战斗（TURN=3）：我方 2 随从 + 对手 2 随从
    ...combatRound(
      3,
      [
        { id: 20, cardId: 'BG_MY_A' },
        { id: 21, cardId: 'BG_MY_B' },
      ],
      [
        { id: 50, cardId: 'BG_OPP_A' },
        { id: 51, cardId: 'BG_OPP_B' },
      ],
    ),
    // 第 2 轮：不再重复放置我方随从（仍在场）；对手新一批
    ...combatRound(
      5,
      [],
      [
        { id: 60, cardId: 'BG_OPP_C' },
        { id: 61, cardId: 'BG_OPP_D' },
        { id: 62, cardId: 'BG_OPP_E' },
      ],
      { placeMyMinions: false },
    ),
  ];
  tracker.feedPower(lines, false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  const withBoards = bg!.heroes.find((h) => h.boards && h.boards.length > 0);
  assert.ok(withBoards, 'expected boards on some hero');
  assert.equal(withBoards!.boards!.length, 2, 'two combat rounds → 2 board records');

  const byTurn = [...withBoards!.boards!].sort((a, b) => a.turn - b.turn);
  assert.equal(byTurn[0].turn, 3);
  assert.deepEqual(byTurn[0].cards.map((c) => c.cardId).sort(), ['BG_OPP_A', 'BG_OPP_B'].sort());
  assert.equal(byTurn[1].turn, 5);
  assert.deepEqual(
    byTurn[1].cards.map((c) => c.cardId).sort(),
    ['BG_OPP_C', 'BG_OPP_D', 'BG_OPP_E'].sort(),
  );

  // lastBoard 兼容：等于最近一次
  assert.ok(withBoards!.lastBoard);
  assert.deepEqual(
    withBoards!.lastBoard!.map((c) => c.cardId).sort(),
    ['BG_OPP_C', 'BG_OPP_D', 'BG_OPP_E'].sort(),
  );

  // 我方战斗快照：首轮战斗开始时场上的两只
  assert.ok(bg!.myCombatBoard, 'expected myCombatBoard');
  assert.equal(bg!.myCombatBoard!.turn, 5, 'latest combat snap turn');
  assert.deepEqual(
    bg!.myCombatBoard!.cards.map((c) => c.cardId).sort(),
    ['BG_MY_A', 'BG_MY_B'].sort(),
  );
});

test('tracker: boards capped at 6 (7 rounds keep newest)', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  const lines = [...bgHeader()];
  // 首轮放入我方随从；后续 6 轮不再重复放置
  for (let i = 0; i < 7; i++) {
    const turn = 3 + i * 2;
    const eidBase = 100 + i * 10;
    lines.push(
      ...combatRound(
        turn,
        i === 0 ? [{ id: 20, cardId: 'BG_MY_A' }] : [],
        [{ id: eidBase, cardId: `BG_OPP_R${i}` }],
        { placeMyMinions: i === 0 },
      ),
    );
  }
  tracker.feedPower(lines, false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  const withBoards = bg!.heroes.find((h) => h.boards && h.boards.length > 0);
  assert.ok(withBoards);
  assert.equal(withBoards!.boards!.length, 6, 'cap at 6');

  const turns = withBoards!.boards!.map((b) => b.turn).sort((a, b) => a - b);
  // 7 轮 turn=3,5,7,9,11,13,15 → 丢掉最旧 3，保留 5..15
  assert.deepEqual(turns, [5, 7, 9, 11, 13, 15]);

  const ids = withBoards!.boards!.map((b) => b.cards[0]?.cardId).sort();
  assert.ok(!ids.includes('BG_OPP_R0'), 'oldest round discarded');
  assert.ok(ids.includes('BG_OPP_R6'));
});

test('tracker: same-turn board overwrite (live attach grows then replaces)', () => {
  const db = new CardsDb(os.tmpdir());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  // 单轮战斗不 commit（不切回我方回合），仅 live attach；同 turn 应只有 1 条
  const lines = [
    ...bgHeader(),
    ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
    P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
    ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION'),
    ...fullEntity(51, 'BG_OPP_B', 'PLAY', 2, 'MINION'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
  ];
  tracker.feedPower(lines, false);

  const bg = tracker.bgVM();
  assert.ok(bg);
  const withBoards = bg!.heroes.find((h) => h.boards && h.boards.length > 0);
  assert.ok(withBoards);
  assert.equal(withBoards!.boards!.length, 1);
  assert.equal(withBoards!.boards![0].turn, 3);
  assert.deepEqual(
    withBoards!.boards![0].cards.map((c) => c.cardId).sort(),
    ['BG_OPP_A', 'BG_OPP_B'].sort(),
  );
  assert.ok(bg!.myCombatBoard);
  assert.deepEqual(
    bg!.myCombatBoard!.cards.map((c) => c.cardId),
    ['BG_MY_A'],
  );
});

test('tracker: 战棋快照按 ZONE_POSITION 保留真实左右顺序', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHeader(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION', { ZONE_POSITION: 2 }),
      ...fullEntity(21, 'BG_MY_B', 'PLAY', 1, 'MINION', { ZONE_POSITION: 1 }),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION', { ZONE_POSITION: 2 }),
      ...fullEntity(51, 'BG_OPP_B', 'PLAY', 2, 'MINION', { ZONE_POSITION: 1 }),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=4'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  const bg = tracker.bgVM()!;
  assert.deepEqual(
    bg.myCombatBoard?.cards.map((c) => c.cardId),
    ['BG_MY_B', 'BG_MY_A'],
  );
  assert.deepEqual(
    bg.heroes.find((h) => h.isNextOpponent)?.lastBoard?.map((c) => c.cardId),
    ['BG_OPP_B', 'BG_OPP_A'],
  );
});

test('tracker: 首次攻击后冻结初始阵容，亡语召唤与死者移区不污染历史', () => {
  const tracker = new Tracker(new CardsDb(os.tmpdir()), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...bgHeader(),
      ...fullEntity(20, 'BG_MY_A', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=1'),
      ...fullEntity(50, 'BG_OPP_A', 'PLAY', 2, 'MINION'),
      ...fullEntity(51, 'BG_OPP_B', 'PLAY', 2, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=20 tag=ATK value=17'),
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=A id=50 zone=PLAY zonePos=1 cardId=BG_OPP_A player=2] EffectCardId= EffectIndex=-1 Target=[entityName=Mine id=20 zone=PLAY zonePos=1 cardId=BG_MY_A player=1] SubOption=-1',
      ),
      P('BLOCK_END'),
      P(
        'TAG_CHANGE Entity=[entityName=A id=50 zone=PLAY zonePos=1 cardId=BG_OPP_A player=2] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(52, 'BG_DEATHRATTLE_TOKEN', 'PLAY', 2, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=4'),
      P('TAG_CHANGE Entity=RivalA#1 tag=CURRENT_PLAYER value=0'),
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  assert.deepEqual(
    tracker
      .bgVM()!
      .heroes.find((h) => h.isNextOpponent)
      ?.lastBoard?.map((c) => c.cardId)
      .sort(),
    ['BG_OPP_A', 'BG_OPP_B'],
  );
  assert.equal(tracker.bgVM()!.myCombatBoard?.cards[0]?.atk, 17);
});
