import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { poolKindOf, POOL_RULES } from '../hs/poolRules';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import {
  fullEntity,
  G,
  gameHeader,
  minimalGameHeader,
  mulliganToTurn1,
  P,
} from './fixtures/powerLog';

function fixtureHeader(): string[] {
  return [
    ...gameHeader(),
    ...fullEntity(10, 'HERO_08', 'PLAY', 1, 'HERO'),
    ...fullEntity(11, 'HERO_01', 'PLAY', 2, 'HERO'),
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    ...mulliganToTurn1(),
  ];
}

function loadGravePoolCards(db: CardsDb): void {
  db.loadFromArray([
    // 普通随从（可复活）
    {
      id: 'MIN_PLAIN',
      dbfId: 201,
      name: 'Plain Minion',
      cost: 2,
      type: 'MINION',
      mechanics: ['TAUNT'],
    },
    // 亡语随从
    {
      id: 'MIN_DR',
      dbfId: 202,
      name: 'Deathrattle Minion',
      cost: 3,
      type: 'MINION',
      mechanics: ['DEATHRATTLE'],
      races: ['MECHANICAL'],
    },
    // 鱼人（无亡语）
    {
      id: 'MIN_MUR',
      dbfId: 203,
      name: 'Murloc Scout',
      cost: 1,
      type: 'MINION',
      races: ['MURLOC'],
    },
    // 亡语鱼人（两池都算）
    {
      id: 'MIN_MUR_DR',
      dbfId: 204,
      name: 'Murloc Deathrattle',
      cost: 4,
      type: 'MINION',
      mechanics: ['DEATHRATTLE'],
      races: ['MURLOC'],
    },
    // 法术进墓地不应进池
    { id: 'SPELL_X', dbfId: 205, name: 'Some Spell', cost: 1, type: 'SPELL' },
    // POOL_RULES 查询卡
    { id: 'BRM_017', dbfId: 301, name: 'Resurrect', cost: 2, type: 'SPELL' },
    { id: 'DAL_724', dbfId: 302, name: 'Mass Resurrection', cost: 9, type: 'SPELL' },
    { id: 'ICC_213', dbfId: 303, name: 'Eternal Servitude', cost: 4, type: 'SPELL' },
    { id: 'OG_133', dbfId: 304, name: "N'Zoth, the Corruptor", cost: 10, type: 'MINION' },
    { id: 'LOE_026', dbfId: 305, name: 'Anyfin Can Happen', cost: 10, type: 'SPELL' },
    { id: 'BOT_912', dbfId: 306, name: "Kangor's Endless Army", cost: 7, type: 'SPELL' },
    { id: 'ICC_835', dbfId: 307, name: 'Hadronox', cost: 9, type: 'MINION' },
  ]);
}

test('grave pools: resurrect / deathrattle / murloc + POOL_RULES dynamicRelated', () => {
  assert.equal(POOL_RULES['BRM_017'], 'resurrect');
  assert.equal(POOL_RULES['OG_133'], 'deathrattle');
  assert.equal(POOL_RULES['LOE_026'], 'murloc');
  assert.equal(POOL_RULES['BOT_912'], 'mech');
  assert.equal(POOL_RULES['ICC_835'], 'taunt');
  assert.equal(poolKindOf('TRL_514'), undefined, 'Belligerent Gnome 不查询墓地');
  assert.equal(poolKindOf('YOD_013'), undefined, '龙鳞祭司不查询墓地');
  assert.equal(poolKindOf('CORE_BRM_017'), 'resurrect');
  assert.equal(poolKindOf('LOOT_507'), 'resurrect');
  assert.equal(poolKindOf('LOOT_507t'), 'resurrect');
  assert.equal(poolKindOf('LOOT_507t2'), 'resurrect');
  assert.equal(poolKindOf('OG_999', '恩佐斯，深渊之神'), 'deathrattle');
  assert.equal(poolKindOf('X_1', 'Anyfin Can Happen'), 'murloc');
  assert.equal(poolKindOf('X_2', '复生鱼人'), undefined, '「复生」随从不应命中复活查询');
  assert.equal(poolKindOf('X_3', "N'Zoth, Last Resort", 'HERO'), undefined, '英雄皮肤不走名称兜底');
  assert.equal(poolKindOf('X_4', 'Anyfin Can Happen', 'WEAPON'), undefined, '非随从 / 法术不兜底');
  assert.equal(poolKindOf('X_5', 'Anyfin Can Happen', 'SPELL'), 'murloc');

  const db = new CardsDb(os.tmpdir());
  loadGravePoolCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureHeader(), false);

  // 我方：普通、亡语、鱼人、亡语鱼人各死一只；普通再死一次（count=2）
  tracker.feedPower(
    [
      ...fullEntity(40, 'MIN_PLAIN', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Plain Minion id=40 zone=PLAY zonePos=1 cardId=MIN_PLAIN player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(41, 'MIN_DR', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Deathrattle Minion id=41 zone=PLAY zonePos=1 cardId=MIN_DR player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(42, 'MIN_MUR', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Murloc Scout id=42 zone=PLAY zonePos=1 cardId=MIN_MUR player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(43, 'MIN_MUR_DR', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Murloc Deathrattle id=43 zone=PLAY zonePos=1 cardId=MIN_MUR_DR player=1] tag=ZONE value=GRAVEYARD ',
      ),
      ...fullEntity(44, 'MIN_PLAIN', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Plain Minion id=44 zone=PLAY zonePos=1 cardId=MIN_PLAIN player=1] tag=ZONE value=GRAVEYARD ',
      ),
      // 法术从 PLAY 进墓地：不进 died 池
      ...fullEntity(50, 'SPELL_X', 'PLAY', 1, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=Some Spell id=50 zone=PLAY zonePos=0 cardId=SPELL_X player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  const grave = tracker.graveVM();
  assert.ok(grave?.pools);

  // 复活池：4 种随从，次数 2+1+1+1=5
  assert.equal(grave!.pools!.resurrect.count, 5);
  assert.deepEqual(grave!.pools!.resurrect.names, [
    'Murloc Scout',
    'Plain Minion',
    'Deathrattle Minion',
    'Murloc Deathrattle',
  ]);

  // 亡语池：MIN_DR + MIN_MUR_DR
  assert.equal(grave!.pools!.deathrattle.count, 2);
  assert.ok(grave!.pools!.resurrect.cards?.some((c) => c.cardId === 'MIN_PLAIN' && c.count === 2));
  assert.equal(grave!.pools!.deathrattle.cards?.length, 2);
  assert.deepEqual(
    grave!.pools!.deathrattle.names.sort(),
    ['Deathrattle Minion', 'Murloc Deathrattle'].sort(),
  );

  // 鱼人池：MIN_MUR + MIN_MUR_DR
  assert.equal(grave!.pools!.murloc.count, 2);
  assert.deepEqual(
    grave!.pools!.murloc.names.sort(),
    ['Murloc Deathrattle', 'Murloc Scout'].sort(),
  );

  // POOL_RULES → dynamicRelated
  const rez = tracker.dynamicRelated('BRM_017');
  assert.ok(rez && rez.kind === 'affected');
  assert.deepEqual(
    rez!.cards.map((c) => c.id).sort(),
    ['MIN_DR', 'MIN_MUR', 'MIN_MUR_DR', 'MIN_PLAIN'].sort(),
  );

  // CORE_ 前缀归一化
  const rezCore = tracker.dynamicRelated('CORE_BRM_017');
  assert.ok(rezCore && rezCore.kind === 'affected');
  assert.equal(rezCore!.cards.length, 4);

  const mass = tracker.dynamicRelated('DAL_724');
  assert.ok(mass && mass.cards.length === 4);

  const eternal = tracker.dynamicRelated('ICC_213');
  assert.ok(eternal && eternal.cards.length === 4);

  const nzoth = tracker.dynamicRelated('OG_133');
  assert.ok(nzoth && nzoth.kind === 'affected');
  assert.deepEqual(nzoth!.cards.map((c) => c.id).sort(), ['MIN_DR', 'MIN_MUR_DR'].sort());

  const anyfin = tracker.dynamicRelated('LOE_026');
  assert.ok(anyfin && anyfin.kind === 'affected');
  assert.deepEqual(anyfin!.cards.map((c) => c.id).sort(), ['MIN_MUR', 'MIN_MUR_DR'].sort());

  assert.deepEqual(
    tracker.dynamicRelated('BOT_912')?.cards.map((c) => c.id),
    ['MIN_DR'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('ICC_835')?.cards.map((c) => c.id),
    ['MIN_PLAIN'],
  );
});

function loadGraveyardCards(db: CardsDb): void {
  db.loadFromArray([
    { id: 'MIN_LO', dbfId: 101, name: 'Low Cost Minion', cost: 1, type: 'MINION' },
    { id: 'MIN_HI', dbfId: 102, name: 'High Cost Minion', cost: 4, type: 'MINION' },
    { id: 'SPELL_X', dbfId: 103, name: 'Discard Spell', cost: 2, type: 'SPELL' },
    { id: 'MIN_MILL', dbfId: 104, name: 'Milled Creature', cost: 3, type: 'MINION' },
    { id: 'SPELL_PLAY', dbfId: 105, name: 'Played Spell', cost: 1, type: 'SPELL' },
  ]);
}

test('tracker: graveyard died / discarded / milled + sort + reset', () => {
  const db = new CardsDb(os.tmpdir());
  loadGraveyardCards(db);
  const tracker = new Tracker(db, () => defaultSettings('zh-CN'));

  tracker.feedPower(fixtureHeader(), false);
  assert.equal(tracker.graveVM(), null);

  // 我方两只随从入场后阵亡（费用不同，用于排序：died 内按费用）
  tracker.feedPower(
    [
      ...fullEntity(40, 'MIN_HI', 'PLAY', 1, 'MINION'),
      ...fullEntity(41, 'MIN_LO', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=High Cost Minion id=40 zone=PLAY zonePos=1 cardId=MIN_HI player=1] tag=ZONE value=GRAVEYARD ',
      ),
      P(
        'TAG_CHANGE Entity=[entityName=Low Cost Minion id=41 zone=PLAY zonePos=2 cardId=MIN_LO player=1] tag=ZONE value=GRAVEYARD ',
      ),
      // 同一只再死一次 → count 累加（再造一只同 id 卡）
      ...fullEntity(42, 'MIN_LO', 'PLAY', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Low Cost Minion id=42 zone=PLAY zonePos=1 cardId=MIN_LO player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 对手弃牌：HAND→GRAVEYARD，不包 PLAY block
  tracker.feedPower(
    [
      ...fullEntity(50, 'SPELL_X', 'HAND', 2, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=Discard Spell id=50 zone=HAND zonePos=1 cardId=SPELL_X player=2] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 我方被磨：DECK→GRAVEYARD
  tracker.feedPower(
    [
      ...fullEntity(60, 'MIN_MILL', 'DECK', 1, 'MINION'),
      P(
        'TAG_CHANGE Entity=[entityName=Milled Creature id=60 zone=DECK zonePos=0 cardId=MIN_MILL player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  // 法术结算进墓地：不应收集（from PLAY 但非 MINION）
  tracker.feedPower(
    [
      ...fullEntity(70, 'SPELL_PLAY', 'PLAY', 1, 'SPELL'),
      P(
        'TAG_CHANGE Entity=[entityName=Played Spell id=70 zone=PLAY zonePos=0 cardId=SPELL_PLAY player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );

  const grave = tracker.graveVM();
  assert.ok(grave);

  // 我方：2 died（MIN_LO×2, MIN_HI×1）+ 1 milled；排序 died 在前，同 kind 按费用
  assert.equal(grave!.mine.length, 3);
  assert.deepEqual(
    grave!.mine.map((c) => [c.cardId, c.kind, c.count, c.cost]),
    [
      ['MIN_LO', 'died', 2, 1],
      ['MIN_HI', 'died', 1, 4],
      ['MIN_MILL', 'milled', 1, 3],
    ],
  );
  assert.equal(grave!.mine[0].name, 'Low Cost Minion');
  assert.equal(grave!.mine[2].name, 'Milled Creature');

  // 对手：1 discarded
  assert.equal(grave!.opp.length, 1);
  assert.equal(grave!.opp[0].cardId, 'SPELL_X');
  assert.equal(grave!.opp[0].kind, 'discarded');
  assert.equal(grave!.opp[0].count, 1);
  assert.equal(grave!.opp[0].name, 'Discard Spell');

  // gameStart 清空
  tracker.feedPower(minimalGameHeader(), false);
  assert.equal(tracker.graveVM(), null);
});
