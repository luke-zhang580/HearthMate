import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { decodeDeckstring } from '../deckstring';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

const L = (s: string) => `D 10:00:00.0000000 ${s}`;
const P = (s: string) => L(`GameState.DebugPrintPower() - ${s}`);
const G = (s: string) => L(`GameState.DebugPrintGame() - ${s}`);

function fullEntity(id: number, cardId: string, zone: string, controller: number, cardType: string): string[] {
  return [
    P(`FULL_ENTITY - Creating ID=${id} CardID=${cardId}`),
    P(`    tag=ZONE value=${zone}`),
    P(`    tag=CONTROLLER value=${controller}`),
    P(`    tag=CARDTYPE value=${cardType}`),
  ];
}

/** 最小开局骨架：我方 PlayerID=1，对手=2，对手三张牌实体 30–32。 */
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
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
    ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
    G('BuildNumber=244584'),
    G('GameType=GT_RANKED'),
    G('FormatType=FT_STANDARD'),
    G('ScenarioID=2'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    // 对手暗抽实体 30 进手牌
    P(
      'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
    ),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function fixtureWithoutOppDraw(): string[] {
  return fixtureLines().filter(
    (line) => !line.includes('id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND'),
  );
}

function writeVarint(n: number, out: number[]): void {
  let v = n >>> 0;
  while (v >= 0x80) {
    out.push((v & 0x7f) | 0x80);
    v >>>= 7;
  }
  out.push(v);
}

/** 测试用：编码极小卡组（singles + 可选 doubles 列表） */
function encodeTinyDeck(heroDbf: number, singles: number[], doubles: number[] = []): string {
  const buf: number[] = [0];
  writeVarint(1, buf); // version
  writeVarint(2, buf); // format standard
  writeVarint(1, buf);
  writeVarint(heroDbf, buf);
  writeVarint(singles.length, buf);
  for (const id of singles) writeVarint(id, buf);
  writeVarint(doubles.length, buf); // doubles
  for (const id of doubles) writeVarint(id, buf);
  writeVarint(0, buf); // n-ofs
  return Buffer.from(buf).toString('base64');
}

const FAKE_CARDS = [
  { id: 'HERO_01', dbfId: 7, name: '加尔鲁什·地狱咆哮', cost: 0, type: 'HERO', cardClass: 'WARRIOR' },
  { id: 'CS2_120', dbfId: 101, name: '河爪豺狼人', cost: 2, type: 'MINION', cardClass: 'NEUTRAL' },
  { id: 'CS2_029', dbfId: 102, name: '火球术', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
  { id: 'CS2_030', dbfId: 103, name: '冰霜新星', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
];

const OPP_DECK_CODE = encodeTinyDeck(7, [101, 102, 103]);

function remById(deck: { cardId: string; remaining: number }[], cardId: string): number {
  const c = deck.find((x) => x.cardId === cardId);
  assert.ok(c, `missing ${cardId}`);
  return c!.remaining;
}

function holdById(deck: { cardId: string; holdChance?: number }[], cardId: string): number | undefined {
  const c = deck.find((x) => x.cardId === cardId);
  assert.ok(c, `missing ${cardId}`);
  return c!.holdChance;
}

test('encodeTinyDeck roundtrip', () => {
  const def = decodeDeckstring(OPP_DECK_CODE);
  assert.deepEqual(
    def.cards.map(([id, n]) => [id, n]).sort((a, b) => a[0] - b[0]),
    [
      [101, 1],
      [102, 1],
      [103, 1],
    ],
  );
});

test('opp deck: play + mill deduct remaining; import-after-play; clear + gameStart', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureLines(), false);
  assert.equal(tracker.oppVM().deckImported, false);
  assert.deepEqual(tracker.oppVM().deck, []);

  assert.equal(tracker.importOpponentDeck('not a deck'), 'invalid');
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);

  let opp = tracker.oppVM();
  assert.equal(opp.deckImported, true);
  assert.equal(
    opp.deckModelReliable,
    false,
    '暗抽身份未揭示时 remaining/deckCount 不能作为精确下一抽概率',
  );
  assert.equal(opp.deck.length, 3);
  assert.equal(opp.holdModelReliable, true, '未知来源手牌仍可计算持有概率');
  assert.equal(opp.holdUnknownHand, 1);
  assert.equal(opp.holdPool, 3);
  assert.equal(holdById(opp.deck, 'CS2_120'), 33);
  assert.equal(holdById(opp.deck, 'CS2_029'), 33);
  assert.equal(holdById(opp.deck, 'CS2_030'), 33);
  assert.equal(remById(opp.deck, 'CS2_120'), 1);
  assert.equal(remById(opp.deck, 'CS2_029'), 1);
  assert.equal(remById(opp.deck, 'CS2_030'), 1);

  // 对手打出河爪豺狼人（HAND→PLAY）
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );

  // 从牌库磨掉火球术（DECK→GRAVEYARD 揭示）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_029',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      // SHOW 块内的 zone 变化在块结束时才发出，补一行触发
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );

  opp = tracker.oppVM();
  assert.equal(opp.deckImported, true);
  assert.equal(opp.deckModelReliable, true, '全部隐藏离库身份结算后概率模型恢复可信');
  assert.equal(opp.holdModelReliable, true);
  assert.equal(holdById(opp.deck, 'CS2_120'), undefined, '已打出且无未知手牌不猜持有');
  assert.equal(holdById(opp.deck, 'CS2_030'), undefined, '确认在牌库且无未知手牌不猜持有');
  assert.equal(remById(opp.deck, 'CS2_120'), 0);
  assert.equal(remById(opp.deck, 'CS2_029'), 0);
  assert.equal(remById(opp.deck, 'CS2_030'), 1);

  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=1 cardId= player=2] CardID=CS2_029',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(
    tracker.oppVM().deckModelReliable,
    false,
    '牌库内隐藏变形即使总数守恒，也不能继续按导入身份承诺概率',
  );

  tracker.feedPower(
    [...fullEntity(99, '', 'DECK', 2, 'INVALID'), P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION')],
    false,
  );
  assert.equal(
    tracker.oppVM().deckModelReliable,
    false,
    '隐藏生成牌洗入后物理牌库与导入模型不守恒，必须撤销概率承诺',
  );

  // 先打出后导入：新局
  const tracker2 = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker2.feedPower(fixtureLines(), false);
  tracker2.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_030',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  assert.equal(tracker2.oppVM().played[0]?.cardId, 'CS2_030');
  assert.equal(tracker2.importOpponentDeck(OPP_DECK_CODE), null);
  const after = tracker2.oppVM();
  assert.equal(after.deckImported, true);
  assert.equal(remById(after.deck, 'CS2_030'), 0);
  assert.equal(remById(after.deck, 'CS2_120'), 1);
  assert.equal(remById(after.deck, 'CS2_029'), 1);

  tracker2.clearOpponentDeck();
  assert.equal(tracker2.oppVM().deckImported, false);
  assert.deepEqual(tracker2.oppVM().deck, []);

  // 再导入后 gameStart 应清空
  assert.equal(tracker2.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker2.oppVM().deckImported, true);
  tracker2.feedPower([P('CREATE_GAME')], false);
  assert.equal(tracker2.oppVM().deckImported, false);
  assert.deepEqual(tracker2.oppVM().deck, []);
});

test('opp deck: 先磨/先抽后导入：milled 与已揭示在手的牌均补扣，且后续打出不双扣', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureLines(), false);
  // 磨掉实体 31：DECK→GRAVEYARD 揭示为火球术（导入前，扣减无处落账）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_029',
      ),
      P('    tag=ZONE value=GRAVEYARD'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  // 开局牌库实体 32 抽出并即时揭示为冰霜新星（origin=drawn，仍在手）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=32 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_030',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );

  // 此刻才导入：已观测的磨牌与已揭示在手的抽牌都要补扣
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  let opp = tracker.oppVM();
  assert.equal(remById(opp.deck, 'CS2_029'), 0, '先磨后导入补扣');
  assert.equal(remById(opp.deck, 'CS2_030'), 0, '抽后揭示在手补扣');
  assert.equal(remById(opp.deck, 'CS2_120'), 1, '未动的牌保持满编');

  // 打出手上那张已知牌：不得再扣（remaining 保持 0）
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=冰霜新星 id=32 zone=HAND zonePos=1 cardId=CS2_030 player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P('TAG_CHANGE Entity=[entityName=冰霜新星 id=32 zone=HAND zonePos=1 cardId=CS2_030 player=2] tag=ZONE value=PLAY '),
      P('BLOCK_END'),
    ],
    false,
  );
  opp = tracker.oppVM();
  assert.equal(opp.played.find((c) => c.cardId === 'CS2_030')?.count, 1);
  assert.equal(remById(opp.deck, 'CS2_030'), 0, '导入时已结算，打出不双扣');
});

test('opp deck: 2-of 不双重扣减（暗抽打出揭示 / 抽时已揭示再打出）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  // fixture：对手实体 30 已暗抽进手（离库时身份未知 → 挂账），31 仍在牌库
  tracker.feedPower(fixtureLines(), false);
  // 2x 河爪豺狼人 + 2x 火球术
  assert.equal(tracker.importOpponentDeck(encodeTinyDeck(7, [], [101, 102])), null);
  let opp = tracker.oppVM();
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(remById(opp.deck, 'CS2_029'), 2);

  // 场景一：暗抽的 30 打出时才揭示为 CS2_120。
  // 打出结算挂账扣 1 次；随后的 reveal 事件不得再扣（回归：双扣会变 0）
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=PLAY'),
      P('BLOCK_END'),
    ],
    false,
  );
  opp = tracker.oppVM();
  assert.equal(opp.played.find((c) => c.cardId === 'CS2_120')?.count, 1);
  assert.equal(remById(opp.deck, 'CS2_120'), 1, '两张同名牌打出 1 张后应剩 1');

  // 场景二：实体 31 抽牌时即揭示为 CS2_029（离库已扣 1 次）
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=31 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_029',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(remById(tracker.oppVM().deck, 'CS2_029'), 1, '抽时揭示只扣离库一次');

  // 随后打出这张已知牌：不得再扣
  tracker.feedPower(
    [
      P(
        'BLOCK_START BlockType=PLAY Entity=[entityName=火球术 id=31 zone=HAND zonePos=1 cardId=CS2_029 player=2] EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      P('TAG_CHANGE Entity=[entityName=火球术 id=31 zone=HAND zonePos=1 cardId=CS2_029 player=2] tag=ZONE value=PLAY '),
      P('BLOCK_END'),
    ],
    false,
  );
  opp = tracker.oppVM();
  assert.equal(opp.played.find((c) => c.cardId === 'CS2_029')?.count, 1);
  assert.equal(remById(opp.deck, 'CS2_029'), 1, '打出已揭示的牌不再二次扣减');
});

test('opp deck: 主阶段匿名生成牌入库后揭示同名，不扣导入原始牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  const code = encodeTinyDeck(7, [103], [101]); // CS2_120 x2 + CS2_030 x1
  assert.equal(tracker.importOpponentDeck(code), null);

  tracker.feedPower(
    [
      ...fullEntity(99, '', 'DECK', 2, 'INVALID'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(opp.deckCount, 3);
  assert.equal(opp.deckModelReliable, true);
});

test('opp deck: 匿名生成牌先入库、后导入时仍不扣同名原始牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  tracker.feedPower([...fullEntity(99, '', 'DECK', 2, 'INVALID')], false);
  const code = encodeTinyDeck(7, [103], [101]); // CS2_120 x2 + CS2_030 x1
  assert.equal(tracker.importOpponentDeck(code), null);

  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(opp.deckCount, 3);
  assert.equal(opp.deckModelReliable, true);
});

test('opp deck: 牌库变形污染只作用于当前对局', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker.oppVM().deckModelReliable, true);
  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=1 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.oppVM().deckModelReliable, false);

  tracker.clearOpponentDeck();
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker.oppVM().deckModelReliable, false, '同局清空并重导不得解除污染');

  tracker.resetSession();
  tracker.resetSession();
  const raw = tracker as unknown as {
    onPower: (event: { type: 'gameStart'; synthesized: true }) => void;
    oppDeckModelTainted: boolean;
  };
  raw.onPower({ type: 'gameStart', synthesized: true });
  assert.equal(raw.oppDeckModelTainted, true, '重复 reset 后的合成重连仍必须保留同局污染');

  tracker.feedPower(fixtureWithoutOppDraw(), false);
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  assert.equal(tracker.oppVM().deckModelReliable, true, '新局必须清除上一局的变形污染');
});

test('opp deck: 匿名生成牌离库揭示后再导入，不回算扣减同名原始牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  tracker.feedPower(
    [
      ...fullEntity(99, '', 'DECK', 2, 'INVALID'),
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=99 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const code = encodeTinyDeck(7, [103], [101]);
  assert.equal(tracker.importOpponentDeck(code), null);
  const opp = tracker.oppVM();
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(opp.deckCount, 3);
  assert.equal(opp.deckModelReliable, true);
});

test('opp deck: 匿名原始牌离库后变形不按新身份扣减，并永久降级本局模型', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  const code = encodeTinyDeck(7, [103], [101]);
  assert.equal(tracker.importOpponentDeck(code), null);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const raw = tracker as unknown as { oppDeckModelTainted: boolean };
  const opp = tracker.oppVM();
  assert.equal(raw.oppDeckModelTainted, true);
  assert.equal(remById(opp.deck, 'CS2_120'), 2, '变形后身份只能作为原始牌数量上界');
  assert.equal(opp.deckModelReliable, false);
});

test('opp deck: 已确认生成实体在牌库内变形不会永久污染模型', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  const code = encodeTinyDeck(7, [103], [101]);
  assert.equal(tracker.importOpponentDeck(code), null);
  tracker.feedPower(
    [
      ...fullEntity(99, 'CS2_120', 'DECK', 2, 'MINION'),
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=河爪豺狼人 id=99 zone=DECK zonePos=0 cardId=CS2_120 player=2] CardID=CS2_030',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=冰霜新星 id=99 zone=DECK zonePos=0 cardId=CS2_030 player=2] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  const raw = tracker as unknown as { oppDeckModelTainted: boolean };
  const opp = tracker.oppVM();
  assert.equal(raw.oppDeckModelTainted, false);
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(remById(opp.deck, 'CS2_030'), 1);
  assert.equal(opp.deckModelReliable, true);
});

test('opp deck: synthesized MAIN_ACTION 快照中的原始牌不误标为生成牌', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('GameEntity EntityID=1'),
      P('    tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
      ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(31, '', 'DECK', 2, 'INVALID'),
      ...fullEntity(32, '', 'DECK', 2, 'INVALID'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=3'),
    ],
    true,
  );
  const code = encodeTinyDeck(7, [103], [101]);
  assert.equal(tracker.importOpponentDeck(code), null);
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND ',
      ),
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const raw = tracker as unknown as { oppDeckGenerated: Set<number> };
  const opp = tracker.oppVM();
  assert.equal(raw.oppDeckGenerated.has(30), false);
  assert.equal(remById(opp.deck, 'CS2_120'), 1);
  assert.equal(opp.deckModelReliable, true);
});

test('opp deck: synthesized 初始快照后的同批 POWER 生成牌仍标 generated', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      P('GameEntity EntityID=1'),
      P('    tag=CARDTYPE value=GAME'),
      P('    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]'),
      P('        tag=CONTROLLER value=1'),
      P('        tag=CARDTYPE value=PLAYER'),
      P('    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]'),
      P('        tag=CONTROLLER value=2'),
      P('        tag=CARDTYPE value=PLAYER'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
      ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
      P(
        'BLOCK_START BlockType=POWER Entity=GameEntity EffectCardId= EffectIndex=-1 Target=0 SubOption=-1',
      ),
      ...fullEntity(99, '', 'DECK', 2, 'INVALID'),
      P('BLOCK_END'),
    ],
    true,
  );
  const raw = tracker as unknown as { oppDeckGenerated: Set<number> };
  assert.equal(raw.oppDeckGenerated.has(30), false);
  assert.equal(raw.oppDeckGenerated.has(99), true);
});

test('opp deck: CHANGE_ENTITY 同块 DECK→HAND 在 zone 扣减前即污染并标 derived', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureWithoutOppDraw(), false);
  const code = encodeTinyDeck(7, [103], [101]);
  assert.equal(tracker.importOpponentDeck(code), null);
  tracker.feedPower(
    [
      P(
        'CHANGE_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('    tag=ZONE value=HAND'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const raw = tracker as unknown as {
    oppDeckModelTainted: boolean;
    oppDeckGenerated: Set<number>;
  };
  const opp = tracker.oppVM();
  assert.equal(raw.oppDeckModelTainted, true);
  assert.equal(raw.oppDeckGenerated.has(30), true);
  assert.equal(remById(opp.deck, 'CS2_120'), 2);
  assert.equal(opp.deckModelReliable, false);
  assert.equal(opp.holdModelReliable, false, '隐藏变形污染后不得伪报持有概率');
  assert.equal(holdById(opp.deck, 'CS2_120'), undefined);
});

test('opp deck: 手牌揭示后该牌持有为 100%', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  tracker.feedPower(
    [
      P(
        'SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=HAND zonePos=0 cardId= player=2] CardID=CS2_120',
      ),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const opp = tracker.oppVM();
  assert.equal(opp.holdModelReliable, true);
  assert.equal(opp.deckModelReliable, true);
  assert.equal(holdById(opp.deck, 'CS2_120'), 100);
  assert.equal(holdById(opp.deck, 'CS2_029'), undefined);
  assert.equal(holdById(opp.deck, 'CS2_030'), undefined);
});

test('opp deck: 未知生成牌在手不计入持有槽，暗抽仍 33%', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray(FAKE_CARDS);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines(), false);
  tracker.feedPower(
    [
      P('FULL_ENTITY - Creating ID=40 CardID='),
      P('    tag=ZONE value=HAND'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  assert.equal(tracker.importOpponentDeck(OPP_DECK_CODE), null);
  const opp = tracker.oppVM();
  assert.equal(opp.holdModelReliable, true);
  assert.equal(opp.holdUnknownHand, 1);
  assert.equal(holdById(opp.deck, 'CS2_120'), 33);
  assert.equal(holdById(opp.deck, 'CS2_029'), 33);
  assert.equal(holdById(opp.deck, 'CS2_030'), 33);
});
