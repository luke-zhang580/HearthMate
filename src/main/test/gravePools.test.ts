import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { poolKindOf, POOL_RULES } from '../hs/poolRules';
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

function fixtureHeader(): string[] {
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
    ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
    ...fullEntity(30, '', 'DECK', 2, 'INVALID'),
    G('PlayerID=1, PlayerName=Me#123'),
    G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN'),
    P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    P('TAG_CHANGE Entity=GameEntity tag=TURN value=1'),
    P('TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1'),
  ];
}

function loadFakeCards(db: CardsDb): void {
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

  const db = new CardsDb(os.tmpdir());
  loadFakeCards(db);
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
