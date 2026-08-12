import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, CardData } from '../cards';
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

/** 假卡：对手法师奥秘池 + 我方随从 + 双方英雄职业映射 */
function fakeCards(): CardData[] {
  return [
    { id: 'HERO_01', dbfId: 7, name: '加尔鲁什·地狱咆哮', cost: 0, type: 'HERO', cardClass: 'WARRIOR', collectible: true },
    { id: 'HERO_08', dbfId: 637, name: '吉安娜·普罗德摩尔', cost: 0, type: 'HERO', cardClass: 'MAGE', collectible: true },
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
    { id: 'CS2_120', dbfId: 1281, name: '河爪豺狼人', cost: 2, type: 'MINION', cardClass: 'NEUTRAL', collectible: true },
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
      P('TAG_CHANGE Entity=[entityName=河爪豺狼人 id=20 zone=HAND zonePos=1 cardId=CS2_120 player=1] tag=ZONE value=PLAY '),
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
