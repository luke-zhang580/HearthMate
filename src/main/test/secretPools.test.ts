import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb, CardData } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  SECRET_MANUAL_ONLY_IDS,
  SECRET_TRIGGER_CONDITIONS,
  SECRET_TRIGGERS,
  secretIdsFromRelatedCards,
  secretSourceEliminations,
  secretsEliminatedBy,
  secretTriggerInfo,
  type SecretTrigger,
  type SecretTriggerCtx,
} from '../hs/secrets';
import {
  fullEntity,
  G,
  gameHeader,
  mulliganToTurn1,
  P,
  rankedGameInfo,
  secretEntity,
} from './fixtures/powerLog';
import { makeTracker } from './fixtures/tracker';
import { cardsDb } from './fixtures/cards';

test('secretIdsFromRelatedCards：必须全是奥秘才收窄', () => {
  assert.equal(secretIdsFromRelatedCards([]), undefined);
  assert.equal(
    secretIdsFromRelatedCards([
      { id: 'EX1_287', type: 'SPELL', mechanics: ['SECRET'] },
      { id: 'CS2_029', type: 'SPELL' },
    ]),
    undefined,
  );
  assert.deepEqual(
    secretIdsFromRelatedCards([
      { id: 'CORE_EX1_287', type: 'SPELL', mechanics: ['SECRET'] },
      { id: 'EX1_289', type: 'SPELL', mechanics: ['SECRET'] },
    ]),
    ['EX1_287', 'EX1_289'],
  );
});

test('secretSourceEliminations：允许集与职业池无交集则放弃', () => {
  const pool = ['EX1_287', 'EX1_289', 'EX1_294'];
  assert.deepEqual(secretSourceEliminations(pool, ['EX1_287']), ['EX1_289', 'EX1_294']);
  assert.deepEqual(secretSourceEliminations(pool, ['EX1_610']), []);
  assert.deepEqual(secretSourceEliminations(pool, undefined), []);
});

test('tracker：创建者 RELATED 全是奥秘时收窄候选', () => {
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
      id: 'EX1_287',
      dbfId: 113,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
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
      set: 'CORE',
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
      set: 'CORE',
    },
    {
      id: 'FYR_FIRE',
      dbfId: 9001,
      name: '火源造密',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'EX1_294'],
    },
    {
      id: 'MIXED_GEN',
      dbfId: 9002,
      name: '混池',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'CS2_029'],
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
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...gameHeader(),
      ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
      ...fullEntity(50, 'FYR_FIRE', 'PLAY', 2, 'MINION'),
      G('GameType=GT_RANKED'),
      G('FormatType=FT_STANDARD'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      ...mulliganToTurn1(),
      P('FULL_ENTITY - Creating ID=70 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('    tag=CREATOR value=50'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  const byId = new Map(vm!.candidates.map((c) => [c.cardId, c.possible]));
  assert.equal(byId.get('EX1_287'), true);
  assert.equal(byId.get('EX1_294'), true);
  assert.equal(byId.get('EX1_289'), false);
});

test('tracker：RELATED 混有非奥秘则不收窄', () => {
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
      id: 'EX1_287',
      dbfId: 113,
      name: '法术反制',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      collectible: true,
      mechanics: ['SECRET'],
      set: 'CORE',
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
      set: 'CORE',
    },
    {
      id: 'MIXED_GEN',
      dbfId: 9002,
      name: '混池',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
      entourage: ['EX1_287', 'CS2_029'],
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
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...gameHeader(),
      ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
      ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
      ...fullEntity(50, 'MIXED_GEN', 'PLAY', 2, 'MINION'),
      G('GameType=GT_RANKED'),
      G('FormatType=FT_STANDARD'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
      P('FULL_ENTITY - Creating ID=70 CardID='),
      P('    tag=ZONE value=SECRET'),
      P('    tag=CONTROLLER value=2'),
      P('    tag=CARDTYPE value=SPELL'),
      P('    tag=CREATOR value=50'),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  assert.equal(vm!.candidates.filter((c) => c.possible).length, vm!.candidates.length);
});

/** 假卡：CORE 标准奥秘 + DALARAN 狂野奥秘 */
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
      id: 'CORE_SECRET',
      dbfId: 9001,
      name: '核心奥秘',
      cost: 3,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
      mechanics: ['SECRET'],
    },
    {
      id: 'DAL_SECRET',
      dbfId: 9002,
      name: '达拉然奥秘',
      cost: 2,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'DALARAN',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ];
}

function fixtureLines(formatType: string): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_01', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    ...rankedGameInfo({ formatType }),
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

function playSecretAndIds(formatType: string): string[] {
  const tracker = makeTracker(cardsDb(fakeCards()));
  tracker.feedPower(fixtureLines(formatType), false);
  tracker.feedPower(
    [...secretEntity(50, 2), P('TAG_CHANGE Entity=GameEntity tag=TURN value=2')],
    false,
  );
  const vm = tracker.secretVM();
  assert.ok(vm);
  return vm.candidates.map((c) => c.cardId).sort();
}

test('secret pool: standard excludes wild-only sets', () => {
  assert.deepEqual(playSecretAndIds('FT_STANDARD'), ['CORE_SECRET']);
});

test('secret pool: wild includes all sets', () => {
  assert.deepEqual(playSecretAndIds('FT_WILD'), ['CORE_SECRET', 'DAL_SECRET']);
});

test('secret pool: CORE 复刻候选经归一化命中基础 id 规则（CORE_CS3_016 → 清算 CS3_016）', () => {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    ...fakeCards(),
    {
      id: 'CORE_CS3_016',
      dbfId: 999001,
      name: '清算',
      cost: 1,
      type: 'SPELL',
      cardClass: 'MAGE',
      set: 'CORE',
      collectible: true,
      mechanics: ['SECRET'],
    },
  ]);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));
  tracker.feedPower(fixtureLines('FT_STANDARD'), false);
  tracker.feedPower(
    [
      ...fullEntity(40, 'CS2_120', 'PLAY', 1, 'MINION'),
      ...secretEntity(50, 2),
      P('TAG_CHANGE Entity=GameEntity tag=TURN value=2'),
    ],
    false,
  );
  const reck = () => tracker.secretVM()!.candidates.find((c) => c.cardId === 'CORE_CS3_016')!;
  assert.equal(reck().possible, true);

  // 我方随从对敌方英雄单次 4 伤且存活；下一动作边界落账
  const atk = (dmg: string[]) =>
    tracker.feedPower(
      [
        P(
          'BLOCK_START BlockType=ATTACK Entity=[entityName=狼 id=40 zone=PLAY zonePos=1 cardId=CS2_120 player=1] EffectCardId= EffectIndex=-1 Target=[entityName=对方英雄 id=11 zone=PLAY zonePos=0 cardId=HERO_08 player=2] SubOption=-1',
        ),
        ...dmg,
        P('BLOCK_END'),
      ],
      false,
    );
  atk([P('TAG_CHANGE Entity=11 tag=DAMAGE value=4')]);
  atk([]);
  assert.equal(reck().possible, false, '规则表按基础 id（CS3_016）命中 CORE 复刻候选');
});

/** 让每个「可确认」条件都满足的上下文：非仅手动的条件必须全部返回 true */
const SATISFIED_CTX: SecretTriggerCtx = {
  ownerMinionsInPlay: 2,
  ownerBoardOccupancy: 2,
  actorMinionsInPlay: 3,
  ownerHandSize: 5,
  actorCardsPlayedThisTurn: 3,
  actorCardsDrawnThisTurn: 2,
  playedEnteredHandThisTurn: true,
  targetHasDivineShield: false,
  attackerIsHero: false,
  diedHasDeathrattle: false,
  isActorTurn: true,
  ownerHasUnknownInPlay: false,
  minionDamageDealt: 3,
};

test('SECRET_MANUAL_ONLY_IDS 与常量 false 条件双向一致（C-07）', () => {
  for (const id of SECRET_MANUAL_ONLY_IDS) {
    assert.ok(SECRET_TRIGGERS[id], `${id} 仅手动但不在触发表`);
    const cond = SECRET_TRIGGER_CONDITIONS[id];
    assert.ok(cond, `${id} 仅手动却没有条件（条件应由 Set 派生）`);
    assert.equal(cond!(SATISFIED_CTX), false, `${id} 仅手动条件必须恒 false`);
    assert.equal(secretTriggerInfo(id).manualOnly, true);
    assert.equal(secretTriggerInfo(id).conditional, false);
  }
  for (const [id, cond] of Object.entries(SECRET_TRIGGER_CONDITIONS)) {
    assert.ok(SECRET_TRIGGERS[id], `${id} 有条件但不在触发表`);
    if (SECRET_MANUAL_ONLY_IDS.has(id)) continue;
    assert.equal(
      cond(SATISFIED_CTX),
      true,
      `${id} 条件在全满足上下文下应为 true，否则它其实是仅手动`,
    );
  }
  // 任一触发都不会把仅手动奥秘排除掉
  const triggers = new Set<SecretTrigger>();
  for (const list of Object.values(SECRET_TRIGGERS)) for (const t of list) triggers.add(t);
  for (const t of triggers) {
    const out = secretsEliminatedBy(t, SATISFIED_CTX);
    for (const id of SECRET_MANUAL_ONLY_IDS)
      assert.ok(!out.includes(id), `${t} 排除了仅手动 ${id}`);
  }
});

test('secretsEliminatedBy 倒排索引与逐表扫描结果一致（C-15）', () => {
  const triggers = new Set<SecretTrigger>();
  for (const list of Object.values(SECRET_TRIGGERS)) for (const t of list) triggers.add(t);
  for (const t of triggers) {
    const expected = Object.entries(SECRET_TRIGGERS)
      .filter(([, list]) => list.includes(t))
      .map(([id]) => id)
      .filter((id) => {
        const cond = SECRET_TRIGGER_CONDITIONS[id];
        return !cond || cond({});
      });
    assert.deepEqual(secretsEliminatedBy(t), expected, `trigger ${t}`);
  }
});
