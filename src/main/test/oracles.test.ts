import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { oracleBaseId, oracleOf, heldOracleCap, ORACLE_RULES } from '../hs/oracles';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

function cs(t: Tracker) {
  return t.debugSessions().cs;
}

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

function header(): string[] {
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
    ...fullEntity(10, 'HERO_04', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_08', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, 'CS2_029', 'HAND', 1, 'SPELL'),
    ...fullEntity(21, 'CS2_074', 'HAND', 1, 'SPELL'),
    ...fullEntity(22, 'CS2_072', 'HAND', 1, 'SPELL'),
    ...fullEntity(23, 'UNK_1', 'HAND', 1, 'SPELL'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function play(id: number, cardId: string, name: string): string[] {
  return [
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=1] tag=ZONE value=PLAY `,
    ),
    P('BLOCK_END'),
  ];
}

function playOpp(id: number, cardId: string, name: string): string[] {
  return [
    ...fullEntity(id, cardId, 'HAND', 2, 'SPELL'),
    P(
      `BLOCK_START BlockType=PLAY Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1`,
    ),
    P(
      `TAG_CHANGE Entity=[entityName=${name} id=${id} zone=HAND zonePos=1 cardId=${cardId} player=2] tag=ZONE value=PLAY `,
    ),
    P('BLOCK_END'),
  ];
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'HERO_04', dbfId: 930, name: 'Valeera', cost: 0, type: 'HERO', cardClass: 'ROGUE' },
    { id: 'HERO_08', dbfId: 7, name: 'Jaina', cost: 0, type: 'HERO', cardClass: 'MAGE' },
    {
      id: 'GIL_598',
      dbfId: 47002,
      name: 'Tess Greymane',
      cost: 7,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: true,
    },
    {
      id: 'CORE_GIL_598',
      dbfId: 86539,
      name: 'Tess Greymane',
      cost: 7,
      type: 'MINION',
      cardClass: 'ROGUE',
      collectible: true,
    },
    {
      id: 'ETC_074',
      dbfId: 2000,
      name: 'Mixtape',
      cost: 1,
      type: 'SPELL',
      cardClass: 'ROGUE',
      collectible: true,
    },
    {
      id: 'TSC_087',
      dbfId: 77609,
      name: 'Commander Sivara',
      cost: 4,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'VAC_304',
      dbfId: 106306,
      name: 'Tidepool Pupil',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
    },
    {
      id: 'TSC_658',
      dbfId: 73713,
      name: 'Hedra the Heretic',
      cost: 6,
      type: 'MINION',
      cardClass: 'DRUID',
      collectible: true,
    },
    {
      id: 'DEEP_004',
      dbfId: 102160,
      name: 'Mantle Shaper',
      cost: 2,
      type: 'MINION',
      cardClass: 'MAGE',
      collectible: true,
    },
    {
      id: 'ETC_113',
      dbfId: 92332,
      name: 'Photographer Fizzle',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      collectible: true,
      mechanics: ['BATTLECRY'],
    },
    {
      id: 'ETC_113t',
      dbfId: 92333,
      name: "Fizzle's Snapshot",
      cost: 1,
      type: 'SPELL',
      cardClass: 'NEUTRAL',
    },
    {
      id: 'DED_509',
      dbfId: 65619,
      name: 'Brilliant Macaw',
      cost: 3,
      type: 'MINION',
      cardClass: 'SHAMAN',
      collectible: true,
      mechanics: ['BATTLECRY'],
    },
    { id: 'CS2_029', dbfId: 1001, name: '火球术', cost: 4, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'CS2_074', dbfId: 1002, name: '致命药膏', cost: 1, type: 'SPELL', cardClass: 'ROGUE' },
    { id: 'CS2_072', dbfId: 1003, name: '背刺', cost: 0, type: 'SPELL', cardClass: 'ROGUE' },
    {
      id: 'CS2_141',
      dbfId: 1004,
      name: '铁炉堡火枪手',
      cost: 3,
      type: 'MINION',
      cardClass: 'NEUTRAL',
      mechanics: ['BATTLECRY'],
    },
    {
      id: 'CS2_120',
      dbfId: 1005,
      name: '河爪豺狼人',
      cost: 2,
      type: 'MINION',
      cardClass: 'NEUTRAL',
    },
    { id: 'CS2_023', dbfId: 1006, name: '奥术智慧', cost: 3, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'CS2_025', dbfId: 1007, name: '魔爆术', cost: 2, type: 'SPELL', cardClass: 'MAGE' },
    { id: 'EX1_277', dbfId: 1008, name: '奥术飞弹', cost: 1, type: 'SPELL', cardClass: 'MAGE' },
  ]);
  return db;
}

test('ORACLE_RULES: Tess / Mixtape / Sivara / Pupil / Fizzle / Macaw + CORE_ 归一化', () => {
  assert.equal(ORACLE_RULES['GIL_598'], 'tess');
  assert.equal(ORACLE_RULES['AV_405'], 'tess');
  assert.equal(oracleOf('AV_405'), 'tess');
  assert.equal(ORACLE_RULES['ETC_074'], 'mixtape');
  assert.equal(ORACLE_RULES['TSC_087'], 'held3');
  assert.equal(ORACLE_RULES['VAC_304'], 'held3');
  assert.equal(ORACLE_RULES['TSC_658'], 'held3');
  assert.equal(ORACLE_RULES['DEEP_004'], 'held3');
  assert.equal(heldOracleCap('TSC_087'), 3);
  assert.equal(heldOracleCap('CORE_VAC_304'), 3);
  assert.equal(heldOracleCap('TSC_658'), Number.POSITIVE_INFINITY);
  assert.equal(heldOracleCap('DEEP_004'), Number.POSITIVE_INFINITY);
  assert.equal(ORACLE_RULES['ETC_113'], 'fizzle');
  assert.equal(ORACLE_RULES['ETC_113t'], 'fizzle');
  assert.equal(ORACLE_RULES['DED_509'], 'macaw');
  assert.equal(oracleOf('CORE_GIL_598'), 'tess');
  assert.equal(oracleOf('VAN_GIL_598'), 'tess');
  assert.equal(oracleOf('CORE_ETC_074'), 'mixtape');
  assert.equal(oracleOf('CORE_VAC_304'), 'held3');
  assert.equal(oracleOf('CORE_ETC_113'), 'fizzle');
  assert.equal(oracleOf('ETC_113t'), 'fizzle');
  assert.equal(oracleOf('CORE_DED_509'), 'macaw');
  assert.equal(oracleOf('LOOT_211'), undefined);
});

test('合成重连保留 Tess/Mixtape/Held3/Fizzle/Macaw Oracle 状态', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const raw = tracker as unknown as {
    game: { inGame: boolean };
    activeCode: string | null;
    myPlayed: Map<string, number>;
    oppPlayed: Map<string, number>;
    heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
    myHand: Map<number, string>;
    fizzleSnapshot: string[] | null;
    lastBattlecryCardId: string | null;
    reconnectDeckState: unknown;
    reconnectOracleState: unknown;
    myPlayerId: number;
    applyActiveDeck: () => void;
    onPower: (ev: unknown) => void;
  };
  cs(tracker).game.inGame = true;
  raw.activeCode = null;
  cs(tracker).myPlayed.set('CS2_029', 1);
  cs(tracker).oppPlayed.set('CS2_074', 1);
  cs(tracker).heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['CS2_023'] });
  cs(tracker).myHand.set(20, 'TSC_087');
  cs(tracker).fizzleSnapshot = ['CS2_029', 'CS2_074'];
  cs(tracker).lastBattlecryCardId = 'CS2_141';
  raw.applyActiveDeck = () => {};

  tracker.resetSession('');
  assert.equal(raw.reconnectDeckState, null, '无 activeCode 时不应伪造卡组快照');
  assert.ok(raw.reconnectOracleState, 'Oracle 快照不依赖 activeCode');
  raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
  assert.equal(cs(tracker).myPlayed.get('CS2_029'), 1);
  assert.equal(cs(tracker).oppPlayed.get('CS2_074'), 1);
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, ['CS2_023']);
  assert.deepEqual(cs(tracker).fizzleSnapshot, ['CS2_029', 'CS2_074']);
  assert.equal(cs(tracker).lastBattlecryCardId, 'CS2_141');
  cs(tracker).myPlayerId = 1;
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: '',
    controller: 1,
    from: 'CREATED',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.deepEqual(
    cs(tracker).heldSpellCasts.get(20)?.spells,
    ['CS2_023'],
    '匿名 catchup FULL_ENTITY 不得提前清空持有期法术',
  );
  raw.onPower({
    type: 'reveal',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    zone: 'HAND',
    premium: 0,
  });
  assert.deepEqual(
    cs(tracker).heldSpellCasts.get(20)?.spells,
    ['CS2_023'],
    'SHOW 揭示同一 Held3 后仍保留重连账',
  );
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'HAND',
    to: 'PLAY',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'PLAY',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, [], '真实下一持有期仍须清空旧账');
});

test('Held3 重连：离手记录不获得 HAND 快照保护，真实回手清空旧账', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const raw = tracker as unknown as {
    game: { inGame: boolean };
    heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
    myPlayerId: number;
    applyActiveDeck: () => void;
    onPower: (ev: unknown) => void;
  };
  cs(tracker).game.inGame = true;
  cs(tracker).heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['CS2_023'] });
  raw.applyActiveDeck = () => {};
  tracker.resetSession('');
  raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
  cs(tracker).myPlayerId = 1;
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'CREATED',
    to: 'PLAY',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, ['CS2_023']);
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'PLAY',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, []);
});

test('Held3 重连：原在手记录若 catchup 已位于 PLAY，保护失效后真实回手清账', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const raw = tracker as unknown as {
    game: { inGame: boolean };
    heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
    myHand: Map<number, string>;
    reconnectHeldReplay: Set<number>;
    myPlayerId: number;
    applyActiveDeck: () => void;
    onPower: (ev: unknown) => void;
  };
  cs(tracker).game.inGame = true;
  cs(tracker).heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['CS2_023'] });
  cs(tracker).myHand.set(20, 'TSC_087');
  raw.applyActiveDeck = () => {};
  tracker.resetSession('');
  raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
  cs(tracker).myPlayerId = 1;
  assert.equal(cs(tracker).reconnectHeldReplay.has(20), true);
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'CREATED',
    to: 'PLAY',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).reconnectHeldReplay.has(20), false);
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 1,
    from: 'PLAY',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, []);
});

test('Held3 重连：catchup 已在对方手牌时撤销保护，回控我方按新持有期清账', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  const raw = tracker as unknown as {
    game: { inGame: boolean };
    heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
    myHand: Map<number, string>;
    reconnectHeldReplay: Set<number>;
    myPlayerId: number;
    applyActiveDeck: () => void;
    onPower: (ev: unknown) => void;
  };
  cs(tracker).game.inGame = true;
  cs(tracker).heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['CS2_023'] });
  cs(tracker).myHand.set(20, 'TSC_087');
  raw.applyActiveDeck = () => {};
  tracker.resetSession('');
  raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
  cs(tracker).myPlayerId = 1;
  raw.onPower({
    type: 'zone',
    entityId: 20,
    cardId: 'TSC_087',
    controller: 2,
    from: 'CREATED',
    to: 'HAND',
    duringMulligan: false,
    beingPlayed: false,
    setupPhase: false,
    premium: 0,
  });
  assert.equal(cs(tracker).reconnectHeldReplay.has(20), false);
  raw.onPower({
    type: 'controlChange',
    entityId: 20,
    cardId: 'TSC_087',
    fromController: 2,
    toController: 1,
    zone: 'HAND',
  });
  assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, []);
});

test('Held3 重连：无先行 zone 的对方 HAND 直接回控也撤销保护（已知/匿名）', () => {
  for (const cardId of ['TSC_087', '']) {
    const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
    const raw = tracker as unknown as {
      game: { inGame: boolean };
      heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
      myHand: Map<number, string>;
      reconnectHeldReplay: Set<number>;
      myPlayerId: number;
      applyActiveDeck: () => void;
      onPower: (ev: unknown) => void;
    };
    cs(tracker).game.inGame = true;
    cs(tracker).heldSpellCasts.set(20, { cardId: 'TSC_087', spells: ['CS2_023'] });
    cs(tracker).myHand.set(20, 'TSC_087');
    raw.applyActiveDeck = () => {};
    tracker.resetSession('');
    raw.onPower({ type: 'gameStart', synthesized: true, logTime: '10:00:00.0000000' });
    cs(tracker).myPlayerId = 1;
    assert.equal(cs(tracker).reconnectHeldReplay.has(20), true);
    raw.onPower({
      type: 'controlChange',
      entityId: 20,
      cardId,
      fromController: 2,
      toController: 1,
      zone: 'HAND',
    });
    assert.equal(cs(tracker).reconnectHeldReplay.has(20), false);
    if (!cardId) {
      raw.onPower({
        type: 'reveal',
        entityId: 20,
        cardId: 'TSC_087',
        controller: 1,
        zone: 'HAND',
        premium: 0,
      });
    }
    assert.deepEqual(cs(tracker).heldSpellCasts.get(20)?.spells, []);
  }
});

test('Tess oracle: 职业未解析时不猜测', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.dynamicRelated('GIL_598'), null);
});

test('Tess oracle: 只列我方已打出的其他职业牌，排除中立与自身职业', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...play(20, 'CS2_029', '火球术'),
      ...play(21, 'CS2_074', '致命药膏'),
      ...fullEntity(24, 'CS2_141', 'HAND', 1, 'MINION'),
      ...play(24, 'CS2_141', '铁炉堡火枪手'),
    ],
    false,
  );
  const dyn = tracker.dynamicRelated('GIL_598');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.deepEqual(
    dyn.cards.map((c) => c.id),
    ['CS2_029'],
  );
  assert.equal(dyn.unknownCount, undefined);
  const core = tracker.dynamicRelated('CORE_GIL_598');
  assert.ok(core && core.kind === 'oracle');
  assert.deepEqual(
    core.cards.map((c) => c.id),
    ['CS2_029'],
  );
  const stash = tracker.dynamicRelated('AV_405');
  assert.ok(stash && stash.kind === 'oracle');
  assert.equal(stash.oracleKind, 'tess');
  assert.deepEqual(
    stash.cards.map((c) => c.id),
    ['CS2_029'],
  );
});

test('Tess oracle: 尚未打出异职业牌时返回空池；未知职业计 unknownCount', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...play(21, 'CS2_074', '致命药膏')], false);
  let dyn = tracker.dynamicRelated('GIL_598');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.deepEqual(dyn.cards, []);
  assert.equal(dyn.unknownCount, undefined);

  tracker.feedPower([...play(23, 'UNK_1', '未知牌')], false);
  dyn = tracker.dynamicRelated('GIL_598');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.equal(dyn.unknownCount, 1);
  assert.deepEqual(dyn.cards, []);
});

test('Mixtape oracle: 对手已打出牌按 cardId 去重，未知身份只计数量', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...play(21, 'CS2_074', '致命药膏'),
      ...playOpp(30, 'CS2_029', '火球术'),
      ...playOpp(31, 'CS2_029', '火球术'),
      ...playOpp(32, 'UNKNOWN_OPP', '未知对手牌'),
    ],
    false,
  );
  const dyn = tracker.dynamicRelated('ETC_074');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.equal(dyn.oracleKind, 'mixtape');
  assert.deepEqual(
    dyn.cards.map((c) => c.id),
    ['CS2_029'],
  );
  assert.equal(dyn.unknownCount, 1);
});

test('held3: 只计持有期间施放的法术，最多 3 张；入手前的施法不计', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...play(21, 'CS2_074', '致命药膏')], false);
  tracker.feedPower([...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION')], false);
  let dyn = tracker.dynamicRelated('VAC_304');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.equal(dyn.oracleKind, 'held3');
  assert.deepEqual(dyn.cards, [], '入手前施放的法术不得计入');

  tracker.feedPower(
    [
      ...play(20, 'CS2_029', '火球术'),
      ...play(22, 'CS2_072', '背刺'),
      ...fullEntity(50, 'CS2_023', 'HAND', 1, 'SPELL'),
      ...play(50, 'CS2_023', '奥术智慧'),
      ...fullEntity(51, 'CS2_025', 'HAND', 1, 'SPELL'),
      ...play(51, 'CS2_025', '魔爆术'),
    ],
    false,
  );
  dyn = tracker.dynamicRelated('VAC_304');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.deepEqual(
    dyn.cards.map((c) => c.id).sort(),
    ['CS2_023', 'CS2_029', 'CS2_072'].sort(),
    '第四张法术不得挤掉前三张',
  );
  assert.ok(!dyn.cards.some((c) => c.id === 'CS2_025'));
  assert.deepEqual(
    tracker
      .dynamicRelated('CORE_VAC_304')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_023', 'CS2_029', 'CS2_072'].sort(),
  );

  tracker.feedPower([...play(40, 'VAC_304', 'Tidepool Pupil')], false);
  assert.deepEqual(
    tracker
      .dynamicRelated('VAC_304')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_023', 'CS2_029', 'CS2_072'].sort(),
    '打出后仍应展示持有期间的法术',
  );

  const hedra = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  hedra.feedPower([...header(), ...fullEntity(60, 'TSC_658', 'HAND', 1, 'MINION')], false);
  hedra.feedPower(
    [
      ...play(20, 'CS2_029', '火球术'),
      ...play(22, 'CS2_072', '背刺'),
      ...fullEntity(50, 'CS2_023', 'HAND', 1, 'SPELL'),
      ...play(50, 'CS2_023', '奥术智慧'),
      ...fullEntity(51, 'CS2_025', 'HAND', 1, 'SPELL'),
      ...play(51, 'CS2_025', '魔爆术'),
    ],
    false,
  );
  assert.deepEqual(
    hedra
      .dynamicRelated('TSC_658')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_023', 'CS2_025', 'CS2_029', 'CS2_072'].sort(),
    'Hedra 持有期不封顶 3 张',
  );
  hedra.feedPower([...fullEntity(61, 'DEEP_004', 'HAND', 1, 'MINION')], false);
  const mantle = hedra.dynamicRelated('DEEP_004');
  assert.equal(mantle?.oracleKind, 'held3');
  assert.deepEqual(mantle?.cards, [], '入手前施放的法术不得计入');
});

test('held3: Sivara 与 Pupil 分实体记账；丢弃清除', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION')], false);
  tracker.feedPower([...play(20, 'CS2_029', '火球术')], false);
  tracker.feedPower([...fullEntity(41, 'TSC_087', 'HAND', 1, 'MINION')], false);
  tracker.feedPower([...play(22, 'CS2_072', '背刺')], false);

  assert.deepEqual(
    tracker
      .dynamicRelated('VAC_304')
      ?.cards.map((c) => c.id)
      .sort(),
    ['CS2_029', 'CS2_072'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('TSC_087')?.cards.map((c) => c.id),
    ['CS2_072'],
  );

  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=Tidepool id=40 zone=HAND zonePos=1 cardId=VAC_304 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(tracker.dynamicRelated('VAC_304')?.cards, [], '未打出就丢弃不得保留列表');
  assert.deepEqual(
    tracker.dynamicRelated('TSC_087')?.cards.map((c) => c.id),
    ['CS2_072'],
  );
});

test('held3: 同名法术占多槽，不去重；缺库法术计入 unknownCount', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION')], false);
  tracker.feedPower(
    [
      ...play(20, 'CS2_029', '火球术'),
      ...fullEntity(52, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...play(52, 'CS2_029', '火球术'),
      ...play(22, 'CS2_072', '背刺'),
    ],
    false,
  );
  const dup = tracker.dynamicRelated('VAC_304');
  assert.deepEqual(
    dup?.cards.map((c) => c.id),
    ['CS2_072', 'CS2_029', 'CS2_029'],
    '同名法术应占 2 槽',
  );

  const unk = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  unk.feedPower([...header(), ...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION')], false);
  unk.feedPower([...play(23, 'UNK_1', '未知法术')], false);
  const dyn = unk.dynamicRelated('VAC_304');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.deepEqual(dyn.cards, []);
  assert.equal(dyn.unknownCount, 1, '缺库法术不得静默丢弃');
});

test('held3: 打出后弹回手清空上一持有期，新施法重新记账', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION')], false);
  tracker.feedPower([...play(20, 'CS2_029', '火球术')], false);
  assert.deepEqual(
    tracker.dynamicRelated('VAC_304')?.cards.map((c) => c.id),
    ['CS2_029'],
  );

  tracker.feedPower([...play(40, 'VAC_304', 'Tidepool Pupil')], false);
  assert.deepEqual(
    tracker.dynamicRelated('VAC_304')?.cards.map((c) => c.id),
    ['CS2_029'],
    '打出后仍应展示持有期间的法术',
  );

  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=Tidepool id=40 zone=PLAY zonePos=1 cardId=VAC_304 player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.deepEqual(tracker.dynamicRelated('VAC_304')?.cards, [], '回手须清空上一持有期');

  tracker.feedPower(
    [...fullEntity(53, 'EX1_277', 'HAND', 1, 'SPELL'), ...play(53, 'EX1_277', '奥术飞弹')],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('VAC_304')?.cards.map((c) => c.id),
    ['EX1_277'],
    '新持有期只记回手后施放的法术',
  );
});

test('held3: 双持时场上旧账不得盖住手里已清空的实体', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'VAC_304', 'HAND', 1, 'MINION'),
      ...fullEntity(41, 'VAC_304', 'HAND', 1, 'MINION'),
    ],
    false,
  );
  tracker.feedPower([...play(20, 'CS2_029', '火球术')], false);
  tracker.feedPower([...play(40, 'VAC_304', 'Tidepool Pupil')], false);
  assert.deepEqual(
    tracker.dynamicRelated('VAC_304')?.cards.map((c) => c.id),
    ['CS2_029'],
    '仍在手里的 #41 此时也记了同一法术，最长列表仍是火球',
  );

  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=Tidepool id=41 zone=HAND zonePos=1 cardId=VAC_304 player=1] tag=ZONE value=DECK ',
      ),
    ],
    false,
  );
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=Tidepool id=41 zone=DECK zonePos=0 cardId=VAC_304 player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('VAC_304')?.cards,
    [],
    '弹回/再入手的手里那张应显示空列表，不得被场上 #40 旧账遮蔽',
  );
});

test('oracleBaseId 去掉 CORE_/VAN_ 前缀', () => {
  assert.equal(oracleBaseId('CORE_VAC_304'), 'VAC_304');
  assert.equal(oracleBaseId('Core_VAC_304'), 'VAC_304');
  assert.equal(oracleBaseId('VAN_GIL_598'), 'GIL_598');
  assert.equal(oracleBaseId('ETC_113'), 'ETC_113');
});

test('fizzle: 打出前展示当前手牌；战吼后快照不随新手牌变化', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'ETC_113', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let dyn = tracker.dynamicRelated('ETC_113');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.equal(dyn.oracleKind, 'fizzle');
  assert.ok(dyn.cards.some((c) => c.id === 'CS2_029'));
  assert.ok(!dyn.cards.some((c) => c.id === 'ETC_113'), '预览不含 Fizzle 自身');
  assert.equal(dyn.unknownCount, 1, 'UNK_1 只计 unknownCount');

  tracker.feedPower([...play(40, 'ETC_113', 'Fizzle')], false);
  dyn = tracker.dynamicRelated('ETC_113');
  const frozen = dyn!.cards.map((c) => c.id).sort();
  assert.ok(!frozen.includes('ETC_113'), '冻结快照不含刚打出的自身');
  assert.equal(dyn!.unknownCount, 1);
  tracker.feedPower(
    [
      ...fullEntity(60, 'CS2_023', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  const after = tracker
    .dynamicRelated('ETC_113')!
    .cards.map((c) => c.id)
    .sort();
  assert.deepEqual(after, frozen, '快照不得被后续入手改写');
  assert.ok(!after.includes('CS2_023'));
});

test('fizzle: 手握两张时预览与冻结都保留另一张', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'ETC_113', 'HAND', 1, 'MINION'),
      ...fullEntity(41, 'ETC_113', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  let dyn = tracker.dynamicRelated('ETC_113');
  assert.ok(
    dyn?.cards.some((c) => c.id === 'ETC_113'),
    '预览应保留未打出的那张 Fizzle',
  );

  tracker.feedPower([...play(40, 'ETC_113', 'Fizzle')], false);
  dyn = tracker.dynamicRelated('ETC_113');
  assert.ok(
    dyn?.cards.some((c) => c.id === 'ETC_113'),
    '冻结快照含手里另一张 Fizzle',
  );
});

test('fizzle: 快照牌可查询，保留顺序/重复且后续 Fizzle 不覆盖首次快照', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(24, 'CS2_029', 'HAND', 1, 'SPELL'),
      ...fullEntity(40, 'ETC_113', 'HAND', 1, 'MINION'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
    ],
    false,
  );
  tracker.feedPower([...play(40, 'ETC_113', 'Fizzle')], false);
  const first = tracker.dynamicRelated('ETC_113t');
  assert.deepEqual(
    first?.cards.map((card) => card.id),
    ['CS2_029', 'CS2_074', 'CS2_072', 'CS2_029'],
  );
  assert.equal(first?.unknownCount, 1);

  tracker.feedPower(
    [
      ...fullEntity(41, 'ETC_113', 'HAND', 1, 'MINION'),
      ...fullEntity(60, 'CS2_023', 'HAND', 1, 'SPELL'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION'),
      ...play(41, 'ETC_113', 'Fizzle again'),
    ],
    false,
  );
  assert.deepEqual(
    tracker.dynamicRelated('ETC_113t')?.cards.map((card) => card.id),
    first?.cards.map((card) => card.id),
  );
});

test('fizzle 打出后成为 macaw 的上一个战吼', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower(
    [
      ...header(),
      ...fullEntity(40, 'ETC_113', 'HAND', 1, 'MINION'),
      ...fullEntity(41, 'DED_509', 'HAND', 1, 'MINION'),
    ],
    false,
  );
  tracker.feedPower([...play(40, 'ETC_113', 'Fizzle')], false);
  assert.deepEqual(
    tracker.dynamicRelated('DED_509')?.cards.map((c) => c.id),
    ['ETC_113'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('CORE_DED_509')?.cards.map((c) => c.id),
    ['ETC_113'],
  );
});

test('macaw: 记录上一个战吼随从，自身与无战吼随从不覆盖', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  tracker.feedPower([...header(), ...fullEntity(40, 'DED_509', 'HAND', 1, 'MINION')], false);
  let dyn = tracker.dynamicRelated('DED_509');
  assert.ok(dyn && dyn.kind === 'oracle');
  assert.equal(dyn.oracleKind, 'macaw');
  assert.deepEqual(dyn.cards, []);

  tracker.feedPower(
    [
      ...fullEntity(41, 'CS2_141', 'HAND', 1, 'MINION'),
      ...play(41, 'CS2_141', '铁炉堡火枪手'),
      ...fullEntity(42, 'CS2_120', 'HAND', 1, 'MINION'),
      ...play(42, 'CS2_120', '河爪豺狼人'),
    ],
    false,
  );
  dyn = tracker.dynamicRelated('DED_509');
  assert.deepEqual(
    dyn?.cards.map((c) => c.id),
    ['CS2_141'],
  );

  tracker.feedPower([...play(40, 'DED_509', 'Macaw')], false);
  dyn = tracker.dynamicRelated('DED_509');
  assert.deepEqual(
    dyn?.cards.map((c) => c.id),
    ['CS2_141'],
    'Macaw 自身不得覆盖上一个战吼',
  );
});
