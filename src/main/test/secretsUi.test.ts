import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, CardData } from '../cards';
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
): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

/** 假卡：对手法师奥秘池 + 我方随从 + 双方英雄职业映射 */
function fakeCards(): CardData[] {
  return [
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什·地狱咆哮',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜·普罗德摩尔',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'EX1_294',
      dbfId: 195,
      name: '镜像实体',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'EX1_287',
      dbfId: 113,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'EX1_289',
      dbfId: 192,
      name: '寒冰护体',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_120',
      dbfId: 1281,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ];
}

/** 我=战士、对手=法师，对局推进到 MAIN_READY */
function fixtureLines(): string[] {
  return [
    P('CREATE_GAME'),
    P('    GameEntity EntityID=1'),
    P('        tag=CARDTYPE value=GAME'),
    P('        tag=ZONE value=PLAY'),
    P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
    P('        tag=CONTROLLER value=1'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=10'),
    P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
    P('        tag=CONTROLLER value=2'),
    P('        tag=CARDTYPE value=PLAYER'),
    P('        tag=HERO_ENTITY value=11'),
    ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(21, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_WILD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P(
      'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_120',
    ),
    P('    tag=ZONE value=HAND'),
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

test('secrets UI pipeline: pool, auto-elim on minion play, toggle', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureLines(), false);
  assert.equal(tracker.secretVM(), null);

  // 对手盖下一个隐藏奥秘（末行 TAG_CHANGE 用于收尾 closePending）
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );

  const vm0 = tracker.secretVM();
  assert.ok(vm0);
  assert.equal(vm0.count, 1);
  const ids0 = vm0.candidates.map((c) => c.cardId).sort();
  assert.deepEqual(ids0, ['EX1_287', 'EX1_289', 'EX1_294']);
  assert.ok(vm0.candidates.every((c) => c.possible));

  // 我方打出随从 → MINION_PLAYED 类（镜像实体）应被排除
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );

  const vm1 = tracker.secretVM();
  assert.ok(vm1);
  const byId = Object.fromEntries(vm1.candidates.map((c) => [c.cardId, c.possible]));
  assert.equal(byId.EX1_294, false); // 镜像实体
  assert.equal(byId.EX1_287, true); // 法术反制
  assert.equal(byId.EX1_289, true); // 寒冰护体

  const board = tracker.boardVM();
  assert.ok(board);
  assert.equal(board!.mine.length, 1);
  assert.equal(board!.mine[0]!.cardId, 'CS2_120');
  assert.equal(board!.mine[0]!.playIndex, 1);

  // 手动排除/恢复法术反制
  tracker.toggleSecret('EX1_287');
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_287')!.possible, false);
  tracker.toggleSecret('EX1_287');
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_287')!.possible, true);

  // 手动排除已被自动排除的镜像实体后，再恢复仍保持自动排除
  tracker.toggleSecret('EX1_294');
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible, false);
  tracker.toggleSecret('EX1_294');
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible, false);
});

test('conditional secrets: 神圣试炼需场上已有 ≥3 随从才可排除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    // 测试用：把神圣试炼放进对手职业（法师）奥秘池
    {
      id: 'LOE_027',
      dbfId: 1387,
      name: '神圣试炼',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_120',
      dbfId: 1281,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
    {
      id: 'CS2_121',
      dbfId: 1282,
      name: '霜狼步兵',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
    {
      id: 'CS2_122',
      dbfId: 1401,
      name: '团队领袖',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
    {
      id: 'CS2_124',
      dbfId: 289,
      name: '狼骑兵',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);

  tracker.feedPower(
    [
      ...fullEntity(60, 'CS2_120', 'HAND', 1, 'MINION'),
      ...fullEntity(61, 'CS2_121', 'HAND', 1, 'MINION'),
      ...fullEntity(62, 'CS2_122', 'HAND', 1, 'MINION'),
      ...fullEntity(63, 'CS2_124', 'HAND', 1, 'MINION'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const trial = () => tracker.secretVM()!.candidates.find((c) => c.cardId === 'LOE_027')!;
  assert.equal(trial().possible, true);

  // 真实打出带 PLAY 块（奥秘触发只认 beingPlayed；裸 ZONE 变更是"强制入场"不触发）
  const play = (id: number, name: string, cardId: string) => {
    tracker.feedPower(
      [
        P(
          `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
        ),
        P(
          `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=PLAY `,
        ),
        P('BLOCK_END'),
      ],
      false,
    );
  };

  // 第 1–3 次打出：场上不足 3 只，神圣试炼本就不会触发 → 不得排除
  play(60, '河爪豺狼人', 'CS2_120');
  assert.equal(trial().possible, true, '场上 0 只时打出不应排除神圣试炼');
  play(61, '霜狼步兵', 'CS2_121');
  assert.equal(trial().possible, true, '场上 1 只时打出不应排除神圣试炼');
  play(62, '团队领袖', 'CS2_122');
  assert.equal(trial().possible, true, '场上 2 只时打出不应排除神圣试炼');

  // 第 4 次：打出前已有 3 只，条件满足而奥秘未触发 → 排除
  play(63, '狼骑兵', 'CS2_124');
  assert.equal(trial().possible, false, '场上已有 3 只再打出未触发才可排除神圣试炼');
});

test('多奥秘连锁：动作触发揭示其一，本动作的排除对其余在场奥秘作废', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);

  // 对手盖下两个隐藏奥秘 + 我方场上一只随从
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('FULL_ENTITY - Creating ID=51 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.count, 2);

  // 我随从攻击对方英雄 → 寒冰护体（EX1_289）本应可排除；
  // 但攻击触发了 50 号奥秘（TRIGGER 块内揭示为寒冰护体）→ 本动作排除全部作废
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
      ),
      P('BLOCK_END'),
      P(
        'BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] CardID=EX1_289',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      P('BLOCK_END'),
    ],
    false,
  );
  const vm1 = tracker.secretVM()!;
  assert.equal(vm1.count, 1, '触发的奥秘已移除');
  assert.equal(
    vm1.candidates.find((c) => c.cardId === 'EX1_289')!.possible,
    true,
    '触发改写动作后，剩余奥秘不得沿用本动作的排除',
  );

  // 第二次攻击无任何触发 → 正常排除寒冰护体
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_289')!.possible,
    false,
    '无触发的攻击正常排除寒冰护体',
  );
});

test('多奥秘缓冲落账：无触发的动作在下一动作边界生效；缓冲期间新盖的奥秘不受旧排除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);

  // 两个隐藏奥秘 + 我方场上随从
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('FULL_ENTITY - Creating ID=51 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const atk = () =>
    tracker.feedPower(
      [
        P(
          'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
        ),
        P('BLOCK_END'),
      ],
      false,
    );
  const barrier = () => tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_289')!;

  // 第一次攻击（无触发）：排除进缓冲，UI 暂不生效
  atk();
  assert.equal(barrier().possible, true, '排除缓冲未落账前候选保留');

  // 缓冲期间对手盖下第三个奥秘：它不在旧动作的 targets 快照内
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=52 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );

  // 第二次攻击（新动作边界）：旧缓冲落账到 50/51，但 52 不受旧排除 →
  // 聚合口径 every(set.has) 不满足 → 寒冰护体仍显示可能
  atk();
  assert.equal(tracker.secretVM()!.count, 3);
  assert.equal(barrier().possible, true, '新盖的奥秘不背旧动作的排除');

  // 第三次攻击：第二次攻击的排除（targets 含 52）落账 → 三个集合齐 → 排除生效
  atk();
  assert.equal(barrier().possible, false, '全部在场奥秘都记账后才判定排除');
});

test('休眠入场不触发打出类奥秘（镜像实体保留候选）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=DORMANT value=1 ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible,
    true,
    '休眠入场不排除镜像实体',
  );
});

test('PLAY 块内 ZONE 先于独立 DORMANT TAG_CHANGE：BLOCK_END 后仍不触发打出类奥秘', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=DORMANT value=1 ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible,
    true,
    'PLAY 块收尾前赶到的 DORMANT 不得当成普通打出',
  );
});

test('SHOW_ENTITY 块内 ZONE 先于 DORMANT：closePending 后仍不触发打出类奥秘', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] CardID=CS2_120',
      ),
      P('    tag=ZONE value=PLAY'),
      P('    tag=DORMANT value=1'),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible,
    true,
    '同一 SHOW 块内后到的 DORMANT 必须赶上 zone 事件',
  );
});

test('强制入场（无 PLAY 块）不触发打出类奥秘', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  // 肮脏的鼠式强制入场：HAND→PLAY 但无 PLAY 块（beingPlayed=false）
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_294')!.possible,
    true,
    '强制入场不排除镜像实体',
  );
});

test('奥秘被偷走（SECRET 区控制权变更）：从活跃奥秘移除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.count, 1);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] tag=CONTROLLER value=1 ',
      ),
    ],
    false,
  );
  assert.equal(tracker.secretVM(), null, '被偷走的奥秘不再计入对手活跃奥秘');
});

test('SECRET fromMe 换控：清 mySecretCards、activeSecrets +1、secretVM.known 含该牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      ...fullEntity(50, 'EX1_289', 'SECRET', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const s = tracker.debugSessions().cs;
  assert.equal(s.mySecretCards.get(50), 'EX1_289');
  assert.equal(tracker.secretVM(), null, '偷走前不是对手奥秘');

  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=寒冰护体 id=50 zone=SECRET zonePos=0 cardId=EX1_289 player=1] tag=CONTROLLER value=2 ',
      ),
    ],
    false,
  );
  assert.equal(s.mySecretCards.has(50), false, '我方奥秘被偷后不得留幽灵条目');
  assert.equal(s.activeSecrets.has(50), true);
  assert.equal(s.activeSecrets.size, 1);
  const vm = tracker.secretVM();
  assert.ok(vm);
  assert.equal(vm!.count, 1);
  assert.ok(
    vm!.known?.some((k) => k.cardId === 'EX1_289'),
    'known 应含被偷走的寒冰护体',
  );
});

test('SECRET toMe 换控带 cardId：清 activeSecrets 并登记 mySecretCards', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.count, 1);
  const raw = tracker as unknown as { onPower: (ev: unknown) => void };
  raw.onPower({
    type: 'controlChange',
    entityId: 50,
    cardId: 'EX1_289',
    fromController: 2,
    toController: 1,
    zone: 'SECRET',
  });
  const s = tracker.debugSessions().cs;
  assert.equal(s.activeSecrets.has(50), false);
  assert.equal(tracker.secretVM(), null);
  assert.equal(s.mySecretCards.get(50), 'EX1_289');
});

test('SECRET toMe 无 cardId + 后续 reveal：揭示后登记 mySecretCards', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] tag=CONTROLLER value=1 ',
      ),
    ],
    false,
  );
  const s = tracker.debugSessions().cs;
  assert.equal(s.activeSecrets.has(50), false);
  assert.equal(s.mySecretCards.has(50), false, '偷取瞬间身份未知不得瞎登记');

  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=1] CardID=EX1_289',
      ),
      P('    tag=ZONE value=SECRET'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(s.mySecretCards.get(50), 'EX1_289', 'SHOW_ENTITY 后补揭示应登记');
});

test('对手回合攻击不排除奥秘（CURRENT_PLAYER 经 UNKNOWN HUMAN PLAYER 切走）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(fakeCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
    ],
    false,
  );
  assert.equal(tracker.gameVM().myTurn, false, '对手回合 myTurn 应为 false');
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_289')!.possible,
    true,
    '对手回合我方随从攻击不得排除寒冰护体',
  );
});

test('额外回合清零出牌计数，正常切回合仍按计数排除抄袭', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'GIL_577',
      dbfId: 48025,
      name: '捕鼠陷阱',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'SCH_706',
      dbfId: 59911,
      name: '抄袭',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_029',
      dbfId: 315,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'CS2_023',
      dbfId: 555,
      name: '奥术智慧',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'CS2_025',
      dbfId: 556,
      name: '奥术射击',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
  ]);
  const playSpell = (id: number, cardId: string) => [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=GRAVEYARD `,
    ),
    P('BLOCK_END'),
  ];

  // —— 正常切回合：打出 1 张后 CURRENT_PLAYER 切走，抄袭应排除 ——
  const t1 = new Tracker(db, () => defaultSettings('zh-CN'));
  t1.feedPower(fixtureLines(), false);
  t1.feedPower(
    [
      ...fullEntity(70, 'CS2_029', 'HAND', 1, 'SPELL'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  t1.feedPower(playSpell(70, 'CS2_029'), false);
  t1.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS'),
    ],
    false,
  );
  assert.equal(t1.debugExtraTurnCandidate(), false, '切到对手后不得残留 extraTurnCandidate');
  assert.equal(
    t1.secretVM()!.candidates.find((c) => c.cardId === 'SCH_706')!.possible,
    false,
    '正常切回合：本回合打出过牌，抄袭应排除',
  );

  // —— TURN 先离开我方：该拍不清零，随后 CP 切走才采样 END_MY_TURN ——
  const tTurnFirst = new Tracker(db, () => defaultSettings('zh-CN'));
  tTurnFirst.feedPower(fixtureLines(), false);
  tTurnFirst.feedPower(
    [
      ...fullEntity(70, 'CS2_029', 'HAND', 1, 'SPELL'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  tTurnFirst.feedPower(playSpell(70, 'CS2_029'), false);
  tTurnFirst.feedPower(
    [
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS'),
    ],
    false,
  );
  assert.equal(
    tTurnFirst.debugExtraTurnCandidate(),
    false,
    'TURN 先离开后不得残留 extraTurnCandidate',
  );
  assert.equal(
    tTurnFirst.secretVM()!.candidates.find((c) => c.cardId === 'SCH_706')!.possible,
    false,
    'TURN 先离开：采样时计数仍在，抄袭应排除',
  );

  // —— 真实切回我方：CURRENT_PLAYER → TURN → MAIN_START_TRIGGERS 不得当成额外回合 ——
  const tReal = new Tracker(db, () => defaultSettings('zh-CN'));
  tReal.feedPower(fixtureLines(), false);
  tReal.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  tReal.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS'),
    ],
    false,
  );
  tReal.feedPower(
    [
      P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    ],
    false,
  );
  assert.equal(
    tReal.debugExtraTurnCandidate(),
    false,
    'CURRENT_PLAYER 先切回我方再 TURN 前进：不是额外回合',
  );
  tReal.feedPower([P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS')], false);
  assert.equal(tReal.debugExtraTurnCandidate(), false, 'MAIN_START_TRIGGERS 不得误确认额外回合');

  // —— 额外回合：打出 2 张后 TURN 前进但 CURRENT_PLAYER 仍是我，MAIN_START_TRIGGERS 确认后
  // 再打 1 张，不得把计数累加到 3 而误排除捕鼠陷阱 ——
  const t2 = new Tracker(db, () => defaultSettings('zh-CN'));
  t2.feedPower(fixtureLines(), false);
  t2.feedPower(
    [
      ...fullEntity(71, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...fullEntity(72, 'CS2_023', 'HAND', 1, 'SPELL'),
      ...fullEntity(73, 'CS2_025', 'HAND', 1, 'SPELL'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  t2.feedPower(playSpell(71, 'CS2_029'), false);
  t2.feedPower(playSpell(72, 'CS2_023'), false);
  t2.feedPower([P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')], false);
  assert.equal(t2.debugExtraTurnCandidate(), true, 'TURN 前进且上一拍 TURN 已是我：挂起额外回合');
  t2.feedPower([P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_START_TRIGGERS')], false);
  assert.equal(t2.debugExtraTurnCandidate(), false, 'MAIN_START_TRIGGERS 确认后应落下候选');
  t2.feedPower(playSpell(73, 'CS2_025'), false);
  assert.equal(
    t2.secretVM()!.candidates.find((c) => c.cardId === 'GIL_577')!.possible,
    true,
    '额外回合出牌计数已清零，第 1 张不得当成第 3 张排除捕鼠陷阱',
  );
});

test('多奥秘 END_MY_TURN 排除在对手首个出牌后落账，不等我方行动', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'SCH_706',
      dbfId: 59911,
      name: '抄袭',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_029',
      dbfId: 315,
      name: '火球术',
      cost: 4,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'CS2_023',
      dbfId: 555,
      name: '奥术智慧',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
    },
  ]);
  const playMine = (id: number, cardId: string) => [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=GRAVEYARD `,
    ),
    P('BLOCK_END'),
  ];
  const playOpp = (id: number, cardId: string) => [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=spell id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] tag=ZONE value=GRAVEYARD `,
    ),
    P('BLOCK_END'),
  ];

  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      ...fullEntity(70, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...fullEntity(80, 'CS2_023', 'HAND', 2, 'SPELL'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('FULL_ENTITY - Creating ID=51 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.count, 2);
  tracker.feedPower(playMine(70, 'CS2_029'), false);
  tracker.feedPower(
    [
      P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const afterFlip = tracker.secretVM()!.candidates.find((c) => c.cardId === 'SCH_706')!;
  assert.equal(afterFlip.possible, true, '多奥秘时 END_MY_TURN 排除应先缓冲，回合翻转当下不得落账');

  tracker.feedPower(playOpp(80, 'CS2_023'), false);
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'SCH_706')!.possible,
    false,
    '对手首个出牌后应提交缓冲：本回合打出过牌，抄袭应排除',
  );
});

test('复生随从死亡不排除救赎；无亡语/复生可排除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'EX1_136',
      dbfId: 140,
      name: '救赎',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_119',
      dbfId: 2003,
      name: '绿洲钳嘴龟',
      cost: 4,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ]);

  const tR = new Tracker(db, () => defaultSettings('zh-CN'));
  tR.feedPower(fixtureLines(), false);
  tR.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('FULL_ENTITY - Creating ID=80 CardID=CS2_120'),
      P('    tag=ZONE value=PLAY'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=MINION'),
      P('    tag=REBORN value=1'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  tR.feedPower([P('TAG_CHANGE Entity=80 tag=ZONE value=GRAVEYARD ')], false);
  assert.equal(
    tR.secretVM()!.candidates.find((c) => c.cardId === 'EX1_136')!.possible,
    true,
    '复生随从死亡不排除救赎',
  );

  const tClear = new Tracker(db, () => defaultSettings('zh-CN'));
  tClear.feedPower(fixtureLines(), false);
  tClear.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      ...fullEntity(81, 'CS2_119', 'PLAY', 2, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  tClear.feedPower([P('TAG_CHANGE Entity=81 tag=ZONE value=GRAVEYARD ')], false);
  assert.equal(
    tClear.secretVM()!.candidates.find((c) => c.cardId === 'EX1_136')!.possible,
    false,
    '无亡语/复生的随从死亡可排除救赎',
  );
});

test('Azerite Vein：本回合抽到再打出才排除；起手牌不排除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'WW_422',
      dbfId: 111111,
      name: 'Azerite Vein',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_120',
      dbfId: 1281,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'WW_422')!.possible, true);

  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(
    tracker.secretVM()!.candidates.find((c) => c.cardId === 'WW_422')!.possible,
    true,
    '未登记入手回合的打出不得排除',
  );

  tracker.feedPower(
    [
      ...fullEntity(60, 'CS2_120', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=60 zone=DECK zonePos=0 cardId=CS2_120 player=1] tag=ZONE value=HAND ',
      ),
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=河爪豺狼人 id=60 zone=HAND zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=60 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY ',
      ),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'WW_422')!.possible, false);
});

test('Shenanigans：本回合抽到第 2 张才排除', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    {
      id: 'HERO_01',
      dbfId: 7,
      name: '加尔鲁什',
      cost: 0,
      type: 'HERO',
      cardClass: 'WARRIOR',
      collectible: true,
    },
    {
      id: 'HERO_08',
      dbfId: 637,
      name: '吉安娜',
      cost: 0,
      type: 'HERO',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'YOP_017',
      dbfId: 111112,
      name: 'Shenanigans',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'CS2_120',
      dbfId: 1281,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  tracker.feedPower(
    [
      ...fullEntity(60, 'CS2_120', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=60 zone=DECK zonePos=0 cardId=CS2_120 player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'YOP_017')!.possible, true);
  tracker.feedPower(
    [
      ...fullEntity(61, 'CS2_120', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=河爪豺狼人 id=61 zone=DECK zonePos=0 cardId=CS2_120 player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.candidates.find((c) => c.cardId === 'YOP_017')!.possible, false);
});

// ---- 清算（CS3_016）：伤害维度排除的端到端正反例 ----

/** 清算测试卡池：基础法师三奥秘 + 清算（测试用放进对手职业池） */
function reckoningCards(): CardData[] {
  return [
    ...fakeCards(),
    {
      id: 'CS3_016',
      dbfId: 62895,
      name: '清算',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ];
}

/** 对手盖下一个隐藏奥秘（id 可指定，末行 TURN 收尾 closePending） */
function hiddenSecretLines(id: number): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=`),
    P('    tag=ZONE value=SECRET'),
    P('    tag=CONTROLLER value=2'),
    P('    tag=CARDTYPE value=SPELL'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
  ];
}

/** 我方随从 40 攻击对方英雄 11，块内可注入伤害行 */
function minionAttackHero(dmgLines: string[]): string[] {
  return [
    P(
      'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=PROPOSED_DEFENDER value=11'),
    ...dmgLines,
    P('BLOCK_END'),
  ];
}

function reckoningTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(reckoningCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'), ...hiddenSecretLines(50)],
    false,
  );
  return tracker;
}

const reckOf = (tracker: Tracker) =>
  tracker.secretVM()!.candidates.find((c) => c.cardId === 'CS3_016')!;

test('清算：随从单次 3 伤且存活，下一动作边界落账后排除（正例）', () => {
  const tracker = reckoningTracker();
  assert.equal(reckOf(tracker).possible, true);

  tracker.feedPower(
    minionAttackHero([
      P('TAG_CHANGE Entity=11 tag=LAST_AFFECTED_BY value=40'),
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=3'),
    ]),
    false,
  );
  // 存活门：攻击者是否活过本动作要等死亡结算，未到下一动作边界不得先落账
  assert.equal(reckOf(tracker).possible, true, '落账边界前缓冲不得生效');

  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, false, '单次 3 伤未触发清算 → 排除');
});

test('清算：单次 2 伤不排除；护甲全吸收（无 DAMAGE 增量）不排除', () => {
  const tracker = reckoningTracker();
  // 2 点伤害：低于阈值
  tracker.feedPower(minionAttackHero([P('TAG_CHANGE Entity=11 tag=DAMAGE value=2')]), false);
  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, true, '2 伤低于清算阈值不得排除');

  // 对方英雄获得 5 甲后被打 3 点：只掉甲（5→2），DAMAGE 无增量 → 无伤害事件
  // （护甲吸收也可能触发真实清算——本项目低估口径只会漏排除，不误排除）
  tracker.feedPower([P('TAG_CHANGE Entity=11 tag=ARMOR value=5')], false);
  tracker.feedPower(minionAttackHero([P('TAG_CHANGE Entity=11 tag=ARMOR value=2')]), false);
  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, true, '护甲吸收边界：无 DAMAGE 增量不得排除');
});

test('清算：攻击者同动作阵亡则不排除（存活门，HDT 同口径）', () => {
  const tracker = reckoningTracker();
  tracker.feedPower(
    [
      ...minionAttackHero([P('TAG_CHANGE Entity=11 tag=DAMAGE value=4')]),
      // 攻击结算后我方随从阵亡（反伤/亡语等）：清算可能因无摧毁目标而未触发
      P(
        'TAG_CHANGE Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  // 用我方抽牌作为下一动作边界（beginSecretAction）
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=21 zone=DECK zonePos=0 cardId= player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.equal(reckOf(tracker).possible, true, '攻击者已离场：清算未必触发过，不得排除');
});

test('清算：对手回合（Hysteria 式强迫攻击）不排除（控制者回合总闸）', () => {
  const tracker = reckoningTracker();
  // 切到对手回合（经 UNKNOWN HUMAN PLAYER 认领）
  tracker.feedPower(
    [P('TAG_CHANGE Entity=UNKNOWN HUMAN PLAYER tag=CURRENT_PLAYER value=1')],
    false,
  );
  assert.equal(tracker.gameVM().myTurn, false);
  tracker.feedPower(minionAttackHero([P('TAG_CHANGE Entity=11 tag=DAMAGE value=5')]), false);
  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, true, '奥秘在其控制者回合不触发，不得排除');
});

test('清算：英雄（武器）造成的伤害不排除（仅随从触发）', () => {
  const tracker = reckoningTracker();
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=ATTACK Entity=[entityName=我方英雄 id=10 zone=PLAY zonePos=0 cardId=HERO_01 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
      ),
      P('TAG_CHANGE Entity=11 tag=DAMAGE value=4'),
      P('BLOCK_END'),
    ],
    false,
  );
  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, true, '英雄不是随从：清算不触发，不得排除');
});

test('清算：多奥秘期间动作触发揭示其一 → 本动作的伤害排除整体作废', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(reckoningCards());
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('FULL_ENTITY - Creating ID=51 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  assert.equal(tracker.secretVM()!.count, 2);
  // 攻击造成 3 伤，但同一动作内 50 号奥秘触发揭示（寒冰护体）→ 缓冲排除全部作废
  tracker.feedPower(
    [
      ...minionAttackHero([P('TAG_CHANGE Entity=11 tag=DAMAGE value=3')]),
      P(
        'BLOCK_START BlockType=TRIGGER Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=50 zone=SECRET zonePos=0 cardId= player=2] CardID=EX1_289',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      P('BLOCK_END'),
    ],
    false,
  );
  tracker.feedPower(minionAttackHero([]), false);
  assert.equal(reckOf(tracker).possible, true, '触发改写动作后，剩余奥秘不得沿用本动作的伤害排除');
});

test('secretVM 候选带触发提示：触发类型 / 条件型 / 仅手动 / 手动排除标记', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'EX1_295',
      dbfId: 28,
      name: '寒冰屏障',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=50 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const byId = Object.fromEntries(tracker.secretVM()!.candidates.map((c) => [c.cardId, c]));
  assert.deepEqual(byId.EX1_294!.triggers, ['MINION_PLAYED'], '镜像实体：打出随从检验');
  assert.equal(byId.EX1_294!.conditional, true, '镜像实体满场不触发 → 条件型');
  assert.equal(byId.EX1_294!.manualOnly, undefined);
  assert.deepEqual(byId.EX1_287!.triggers, ['SPELL_PLAYED']);
  assert.equal(byId.EX1_287!.conditional, undefined, '法术反制无附加条件');
  assert.equal(byId.EX1_295!.manualOnly, true, '寒冰屏障不在触发表 → 仅手动');
  assert.equal(byId.EX1_295!.triggers, undefined);
  assert.equal(byId.EX1_294!.manual, undefined);
  tracker.toggleSecret('EX1_287');
  const after = tracker.secretVM()!.candidates.find((c) => c.cardId === 'EX1_287')!;
  assert.equal(after.manual, true);
  assert.equal(after.possible, false);
});
