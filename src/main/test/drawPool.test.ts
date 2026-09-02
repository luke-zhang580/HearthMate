import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { cardMatchesDrawPool, DRAW_POOL_RULES, drawPoolOf } from '../hs/poolRules';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';

function varint(n: number): number[] {
  const out: number[] = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n) b |= 0x80;
    out.push(b);
  } while (n);
  return out;
}

function makeCode(opts: { heroes: number[]; x1?: number[] }): string {
  const bytes: number[] = [
    0,
    ...varint(1),
    ...varint(2),
    ...varint(opts.heroes.length),
    ...opts.heroes.flatMap(varint),
    ...varint((opts.x1 ?? []).length),
    ...(opts.x1 ?? []).flatMap(varint),
    ...varint(0),
    ...varint(0),
  ];
  return Buffer.from(bytes).toString('base64');
}

function makeDb(): CardsDb {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'HERO_08', dbfId: 930, name: 'Jaina', cost: 0, type: 'HERO', collectible: true },
    {
      id: 'LOOT_211',
      dbfId: 45531,
      name: 'Elven Minstrel',
      cost: 4,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'CORE_LOOT_211',
      dbfId: 45532,
      name: 'Elven Minstrel',
      cost: 4,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'UNG_020',
      dbfId: 41153,
      name: 'Arcanologist',
      cost: 2,
      type: 'MINION',
      collectible: true,
    },
    { id: 'GIL_581', dbfId: 47692, name: 'Sandbinder', cost: 4, type: 'MINION', collectible: true },
    {
      id: 'ICC_801',
      dbfId: 42948,
      name: 'Howling Commander',
      cost: 3,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'UNG_913',
      dbfId: 41304,
      name: "Tol'vir Warden",
      cost: 5,
      type: 'MINION',
      collectible: true,
    },
    { id: 'MIN_A', dbfId: 101, name: '普通随从', cost: 3, type: 'MINION', collectible: true },
    { id: 'SPL_A', dbfId: 102, name: '普通法术', cost: 2, type: 'SPELL', collectible: true },
    {
      id: 'SEC_A',
      dbfId: 103,
      name: '奥秘法术',
      cost: 3,
      type: 'SPELL',
      mechanics: ['SECRET'],
      collectible: true,
    },
    {
      id: 'ELE_A',
      dbfId: 104,
      name: '元素随从',
      cost: 4,
      type: 'MINION',
      races: ['ELEMENTAL'],
      collectible: true,
    },
    {
      id: 'SHD_A',
      dbfId: 105,
      name: '圣盾随从',
      cost: 2,
      type: 'MINION',
      mechanics: ['DIVINE_SHIELD'],
      collectible: true,
    },
    { id: 'C1_A', dbfId: 106, name: '一费随从', cost: 1, type: 'MINION', collectible: true },
    { id: 'C2_A', dbfId: 107, name: '二费随从', cost: 2, type: 'MINION', collectible: true },
    {
      id: 'ATK1_A',
      dbfId: 108,
      name: '一攻随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      attack: 1,
    },
    {
      id: 'ATK0_A',
      dbfId: 109,
      name: '零攻随从',
      cost: 1,
      type: 'MINION',
      collectible: true,
      attack: 0,
    },
    {
      id: 'ATK3_A',
      dbfId: 110,
      name: '三攻随从',
      cost: 3,
      type: 'MINION',
      collectible: true,
      attack: 3,
    },
    { id: 'BOT_909', dbfId: 48993, name: 'Crystology', cost: 1, type: 'SPELL', collectible: true },
    {
      id: 'DINO_411',
      dbfId: 117890,
      name: 'Holy Eggbearer',
      cost: 2,
      type: 'MINION',
      collectible: true,
      attack: 2,
    },
    { id: 'EX1_317', dbfId: 860, name: 'Sense Demons', cost: 3, type: 'SPELL', collectible: true },
    {
      id: 'DEM_A',
      dbfId: 111,
      name: '恶魔随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      races: ['DEMON'],
    },
    {
      id: 'MUR_A',
      dbfId: 112,
      name: '鱼人随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      races: ['MURLOC'],
    },
    {
      id: 'PIR_A',
      dbfId: 113,
      name: '海盗随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      races: ['PIRATE'],
    },
    {
      id: 'MEC_A',
      dbfId: 114,
      name: '机械随从',
      cost: 3,
      type: 'MINION',
      collectible: true,
      races: ['MECHANICAL'],
    },
    {
      id: 'BEA_A',
      dbfId: 115,
      name: '野兽随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      races: ['BEAST'],
    },
    { id: 'SPL5_A', dbfId: 116, name: '五费法术', cost: 5, type: 'SPELL', collectible: true },
    { id: 'SPL4_A', dbfId: 117, name: '四费法术', cost: 4, type: 'SPELL', collectible: true },
    {
      id: 'CFM_905',
      dbfId: 40634,
      name: 'Small-Time Recruits',
      cost: 3,
      type: 'SPELL',
      collectible: true,
    },
    { id: 'ICC_089', dbfId: 42763, name: 'Ice Fishing', cost: 2, type: 'SPELL', collectible: true },
    {
      id: 'NEW1_016',
      dbfId: 530,
      name: "Captain's Parrot",
      cost: 2,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'ULD_726',
      dbfId: 53974,
      name: 'Ancient Mysteries',
      cost: 2,
      type: 'SPELL',
      collectible: true,
    },
    {
      id: 'TRL_244',
      dbfId: 50044,
      name: 'Predatory Instincts',
      cost: 4,
      type: 'SPELL',
      collectible: true,
    },
    { id: 'DAL_604', dbfId: 53250, name: 'Ursatron', cost: 3, type: 'MINION', collectible: true },
    {
      id: 'ICC_415',
      dbfId: 42707,
      name: 'Stitched Tracker',
      cost: 3,
      type: 'MINION',
      collectible: true,
    },
    {
      id: 'BOT_291',
      dbfId: 48445,
      name: 'Storm Chaser',
      cost: 4,
      type: 'MINION',
      collectible: true,
    },
    { id: 'WEAP_A', dbfId: 118, name: '测试武器', cost: 3, type: 'WEAPON', collectible: true },
    {
      id: 'HP1_A',
      dbfId: 119,
      name: '一血随从',
      cost: 1,
      type: 'MINION',
      collectible: true,
      health: 1,
    },
    {
      id: 'HP2_A',
      dbfId: 120,
      name: '二血随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      health: 2,
    },
    {
      id: 'RUSH_M',
      dbfId: 121,
      name: '突袭随从',
      cost: 2,
      type: 'MINION',
      collectible: true,
      mechanics: ['RUSH'],
    },
    {
      id: 'DR_M',
      dbfId: 122,
      name: '亡语随从',
      cost: 3,
      type: 'MINION',
      collectible: true,
      mechanics: ['DEATHRATTLE'],
    },
    {
      id: 'COMBO_A',
      dbfId: 123,
      name: '连击牌',
      cost: 2,
      type: 'SPELL',
      collectible: true,
      mechanics: ['COMBO'],
    },
    {
      id: 'OC_A',
      dbfId: 124,
      name: '流放牌',
      cost: 1,
      type: 'SPELL',
      collectible: true,
      mechanics: ['OUTCAST'],
    },
    {
      id: 'LS_A',
      dbfId: 125,
      name: '吸血牌',
      cost: 2,
      type: 'SPELL',
      collectible: true,
      mechanics: ['LIFESTEAL'],
    },
    {
      id: 'DR_HI',
      dbfId: 126,
      name: '高费亡语',
      cost: 5,
      type: 'MINION',
      collectible: true,
      mechanics: ['DEATHRATTLE'],
    },
    {
      id: 'DRAG_A',
      dbfId: 127,
      name: '龙随从',
      cost: 3,
      type: 'MINION',
      collectible: true,
      races: ['DRAGON'],
    },
  ]);
  return db;
}

test('DRAW_POOL_RULES: 已核实查询卡 + CORE_/VAN_ 归一化', () => {
  assert.deepEqual(DRAW_POOL_RULES['LOOT_211'], { type: 'MINION' });
  assert.deepEqual(drawPoolOf('CORE_LOOT_211'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('VAN_UNG_020'), { mechanic: 'SECRET' });
  assert.deepEqual(DRAW_POOL_RULES['BOT_909'], { type: 'MINION', attack: 1 });
  assert.deepEqual(drawPoolOf('DINO_411'), { type: 'MINION', attack: 0 });
  assert.deepEqual(drawPoolOf('EX1_317'), { type: 'MINION', race: 'DEMON' });
  assert.deepEqual(drawPoolOf('VAN_EX1_317'), { type: 'MINION', race: 'DEMON' });
  assert.deepEqual(drawPoolOf('CFM_905'), { type: 'MINION', cost: 1 });
  assert.deepEqual(drawPoolOf('CORE_ICC_089'), { type: 'MINION', race: 'MURLOC' });
  assert.deepEqual(drawPoolOf('NEW1_016'), { type: 'MINION', race: 'PIRATE' });
  assert.deepEqual(drawPoolOf('ULD_726'), { mechanic: 'SECRET' });
  assert.deepEqual(drawPoolOf('TRL_244'), { type: 'MINION', race: 'BEAST' });
  assert.deepEqual(drawPoolOf('DAL_604'), { type: 'MINION', race: 'MECHANICAL' });
  assert.deepEqual(drawPoolOf('ICC_415'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('BOT_291'), { type: 'SPELL', minCost: 5 });
  assert.deepEqual(drawPoolOf('BOT_509'), { type: 'MINION', mechanic: 'DEATHRATTLE' });
  assert.deepEqual(drawPoolOf('CORE_GIL_580'), { type: 'MINION', mechanic: 'RUSH' });
  assert.deepEqual(drawPoolOf('LOOT_033'), { type: 'WEAPON' });
  assert.deepEqual(drawPoolOf('ULD_438'), { type: 'MINION', health: 1 });
  assert.deepEqual(drawPoolOf('SCH_422'), { mechanic: 'OUTCAST' });
  assert.equal(drawPoolOf('CS2_029'), undefined);
  assert.deepEqual(drawPoolOf('BOT_242'), {});
  assert.deepEqual(drawPoolOf('CORE_DMF_194'), { type: 'MINION', race: 'DRAGON' });
  assert.deepEqual(drawPoolOf('WON_110'), { type: 'MINION', mechanic: 'TAUNT' });
  assert.deepEqual(drawPoolOf('TLC_432'), { type: 'MINION', mechanic: 'DEATHRATTLE', maxCost: 3 });
  assert.equal(drawPoolOf('GIL_578')?.any?.length, 3);
  assert.equal(drawPoolOf('VAC_528')?.hasRace, true);
  assert.equal(drawPoolOf('CORE_AV_328')?.any?.length, 2);
  assert.equal(drawPoolOf('TSC_072')?.any?.length, 2);
  assert.equal(drawPoolOf('CORE_BAR_551')?.any?.length, 3);
  assert.equal(drawPoolOf('TOY_882')?.any?.length, 2);
  assert.equal(drawPoolOf('NX2_023')?.hasRace, true);
  assert.deepEqual(drawPoolOf('AT_079'), { mechanic: 'SECRET' });
  assert.deepEqual(drawPoolOf('WON_334'), { mechanic: 'SECRET' });
  assert.deepEqual(drawPoolOf('CORE_ICC_086'), { mechanic: 'SECRET' });
  assert.deepEqual(drawPoolOf('YOD_028'), { type: 'MINION', cost: 1 });
  assert.deepEqual(drawPoolOf('LOOT_309'), { type: 'MINION', maxCost: 4 });
  assert.deepEqual(drawPoolOf('OG_290'), { type: 'MINION', cost: 10 });
  assert.deepEqual(drawPoolOf('ONY_009'), { type: 'MINION', race: 'BEAST', maxCost: 5 });
  assert.deepEqual(drawPoolOf('WON_345'), { type: 'MINION', mechanic: 'TAUNT' });
  assert.deepEqual(drawPoolOf('TLC_438'), { type: 'SPELL', maxCost: 2 });
  assert.deepEqual(drawPoolOf('SCH_305'), {});
  assert.equal(drawPoolOf('TOY_812')?.any?.length, 3);
  assert.equal(drawPoolOf('WW_440')?.any?.length, 2);
  assert.equal(drawPoolOf('BOT_404')?.any?.length, 4);
  assert.equal(drawPoolOf('TLC_236')?.any?.length, 4);
  assert.deepEqual(drawPoolOf('DAL_059'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('TTN_430'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('WW_392'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('TOY_884'), { type: 'MINION', race: 'DEMON' });
  assert.deepEqual(drawPoolOf('WON_028'), { type: 'MINION', race: 'BEAST', maxCost: 3 });
  assert.deepEqual(drawPoolOf('CS3_015'), { type: 'MINION', race: 'BEAST' });
  assert.deepEqual(drawPoolOf('LEG_CS3_015'), { type: 'MINION', race: 'BEAST' });
  assert.deepEqual(drawPoolOf('UNG_029'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('JAIL_882'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('LEG_RLK_224'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('DMF_516'), {});
  assert.deepEqual(drawPoolOf('DAL_173'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('TIME_870'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('DINO_131'), { type: 'MINION', race: 'BEAST' });
  assert.deepEqual(drawPoolOf('JAIL_906'), { type: 'MINION', race: 'DEMON' });
  assert.deepEqual(drawPoolOf('NX2_026'), { type: 'MINION', race: 'DEMON' });
  assert.deepEqual(drawPoolOf('AV_101'), { type: 'SPELL', spellSchool: 'FROST' });
  assert.deepEqual(drawPoolOf('CORE_REV_318'), { type: 'SPELL', spellSchool: 'NATURE' });
  assert.deepEqual(drawPoolOf('WON_095'), { type: 'SPELL', spellSchool: 'SHADOW' });
  assert.deepEqual(drawPoolOf('END_003'), { type: 'MINION', race: 'UNDEAD' });
  assert.deepEqual(drawPoolOf('NX2_014'), { type: 'SPELL', cost: 1 });
  assert.deepEqual(drawPoolOf('TOY_391'), { type: 'MINION', minCost: 5 });
  assert.deepEqual(drawPoolOf('TOY_504'), { type: 'SPELL', minCost: 5 });
  assert.deepEqual(drawPoolOf('DED_003'), { type: 'SPELL', mechanic: 'CHOOSE_ONE' });
  assert.deepEqual(drawPoolOf('TSC_702'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('ETC_364'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('DMF_515'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('REV_938'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('CORE_REV_938'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('SW_095'), { mechanic: 'OVERLOAD' });
  assert.deepEqual(drawPoolOf('TOY_388'), { type: 'MINION' });
  assert.deepEqual(drawPoolOf('TTN_951'), { mechanic: 'CHOOSE_ONE' });
  assert.deepEqual(drawPoolOf('VAC_431'), { type: 'SPELL' });
  assert.deepEqual(drawPoolOf('WW_425'), { type: 'SPELL', spellSchool: 'ARCANE' });
  assert.deepEqual(drawPoolOf('WW_429'), { type: 'MINION', race: 'ELEMENTAL' });
  assert.deepEqual(drawPoolOf('WON_090'), { mechanic: 'OVERLOAD' });
  assert.deepEqual(drawPoolOf('ETC_840'), { type: 'MINION', race: 'BEAST' });
  assert.deepEqual(drawPoolOf('GDB_728'), { namePrefix: 'Libram of' });
});

test('cardMatchesDrawPool: 类型 / 奥秘 / 种族 / 圣盾 / 费用 / 攻击', () => {
  const minion = { type: 'MINION', cost: 3 };
  const spell = { type: 'SPELL', cost: 2 };
  const secret = { type: 'SPELL', cost: 3, mechanics: ['SECRET'] };
  const elem = { type: 'MINION', cost: 4, races: ['ELEMENTAL'] };
  const shield = { type: 'MINION', cost: 2, mechanics: ['DIVINE_SHIELD'] };
  const c1 = { type: 'MINION', cost: 1 };
  const atk1 = { type: 'MINION', cost: 2, attack: 1 };
  const atk0 = { type: 'MINION', cost: 1, attack: 0 };
  assert.equal(cardMatchesDrawPool(minion, { type: 'MINION' }), true);
  assert.equal(cardMatchesDrawPool(spell, { type: 'MINION' }), false);
  assert.equal(cardMatchesDrawPool(secret, { mechanic: 'SECRET' }), true);
  assert.equal(cardMatchesDrawPool(spell, { mechanic: 'SECRET' }), false);
  assert.equal(cardMatchesDrawPool(elem, { type: 'MINION', race: 'ELEMENTAL' }), true);
  assert.equal(cardMatchesDrawPool(minion, { type: 'MINION', race: 'ELEMENTAL' }), false);
  assert.equal(cardMatchesDrawPool(shield, { type: 'MINION', mechanic: 'DIVINE_SHIELD' }), true);
  assert.equal(cardMatchesDrawPool(minion, { type: 'MINION', mechanic: 'DIVINE_SHIELD' }), false);
  assert.equal(cardMatchesDrawPool(c1, { type: 'MINION', cost: 1 }), true);
  assert.equal(cardMatchesDrawPool(minion, { type: 'MINION', cost: 1 }), false);
  assert.equal(cardMatchesDrawPool(atk1, { type: 'MINION', attack: 1 }), true);
  assert.equal(cardMatchesDrawPool(atk0, { type: 'MINION', attack: 1 }), false);
  assert.equal(cardMatchesDrawPool(atk0, { type: 'MINION', attack: 0 }), true);
  assert.equal(cardMatchesDrawPool(minion, { type: 'MINION', attack: 0 }), false);
  assert.equal(
    cardMatchesDrawPool({ type: 'SPELL', cost: 5 }, { type: 'SPELL', minCost: 5 }),
    true,
  );
  assert.equal(
    cardMatchesDrawPool({ type: 'SPELL', cost: 4 }, { type: 'SPELL', minCost: 5 }),
    false,
  );
  assert.equal(cardMatchesDrawPool({ type: 'WEAPON', cost: 3 }, { type: 'WEAPON' }), true);
  assert.equal(cardMatchesDrawPool({ type: 'MINION', cost: 3 }, { type: 'WEAPON' }), false);
  assert.equal(
    cardMatchesDrawPool({ type: 'MINION', cost: 1, health: 1 }, { type: 'MINION', health: 1 }),
    true,
  );
  assert.equal(
    cardMatchesDrawPool({ type: 'MINION', cost: 1, health: 2 }, { type: 'MINION', health: 1 }),
    false,
  );
  assert.equal(
    cardMatchesDrawPool({ type: 'SPELL', cost: 2, mechanics: ['COMBO'] }, { mechanic: 'COMBO' }),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 3, mechanics: ['DEATHRATTLE'] },
      { mechanic: 'DEATHRATTLE', maxCost: 3 },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 5, mechanics: ['DEATHRATTLE'] },
      { mechanic: 'DEATHRATTLE', maxCost: 3 },
    ),
    false,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 2, races: ['BEAST'] },
      { type: 'MINION', hasRace: true },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool({ type: 'MINION', cost: 2 }, { type: 'MINION', hasRace: true }),
    false,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 2, mechanics: ['RUSH'] },
      { any: [{ mechanic: 'RUSH' }, { mechanic: 'LIFESTEAL' }] },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 2 },
      { any: [{ mechanic: 'RUSH' }, { mechanic: 'LIFESTEAL' }] },
    ),
    false,
  );
  assert.equal(cardMatchesDrawPool({ type: 'SPELL', cost: 1 }, {}), true);
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 2, spellSchool: 'FROST' },
      { type: 'SPELL', spellSchool: 'FROST' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 2, spellSchool: 'FIRE' },
      { type: 'SPELL', spellSchool: 'FROST' },
    ),
    false,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 1, mechanics: ['CHOOSE_ONE'] },
      { type: 'SPELL', mechanic: 'CHOOSE_ONE' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 3, mechanics: ['CHOOSE_ONE'] },
      { type: 'SPELL', mechanic: 'CHOOSE_ONE' },
    ),
    false,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 1, mechanics: ['OVERLOAD'] },
      { mechanic: 'OVERLOAD' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 2, spellSchool: 'ARCANE' },
      { type: 'SPELL', spellSchool: 'ARCANE' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 3, mechanics: ['CHOOSE_ONE'] },
      { mechanic: 'CHOOSE_ONE' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'SPELL', cost: 1, name: 'Libram of Hope' },
      { namePrefix: 'Libram of' },
    ),
    true,
  );
  assert.equal(
    cardMatchesDrawPool(
      { type: 'MINION', cost: 3, name: 'Aldor Attendant' },
      { namePrefix: 'Libram of' },
    ),
    false,
  );
});

test('dynamicRelated: 无卡组不猜测抽牌池', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.dynamicRelated('LOOT_211'), null);
  assert.equal(tracker.dynamicRelated('CORE_LOOT_211'), null);
});

test('dynamicRelated: 精灵吟游诗人只列剩余随从，法术除外', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102, 45531] })), null);
  const dyn = tracker.dynamicRelated('LOOT_211');
  assert.ok(dyn && dyn.kind === 'drawpool');
  assert.deepEqual(dyn.cards.map((c) => c.id).sort(), ['LOOT_211', 'MIN_A'].sort());
  const core = tracker.dynamicRelated('CORE_LOOT_211');
  assert.ok(core && core.kind === 'drawpool');
  assert.deepEqual(core.cards.map((c) => c.id).sort(), dyn.cards.map((c) => c.id).sort());
});

test('dynamicRelated: 牌库无匹配时仍返回空抽牌池（不回落受影响的牌）', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [102] })), null);
  const dyn = tracker.dynamicRelated('ICC_801');
  assert.ok(dyn && dyn.kind === 'drawpool');
  assert.deepEqual(dyn.cards, []);
});

test('dynamicRelated: 奥秘 / 元素 / 圣盾 / 1 费随从过滤器', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(
    tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102, 103, 104, 105, 106, 107] })),
    null,
  );
  assert.deepEqual(
    tracker.dynamicRelated('UNG_020')?.cards.map((c) => c.id),
    ['SEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('AT_079')?.cards.map((c) => c.id),
    ['SEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('WON_334')?.cards.map((c) => c.id),
    ['SEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GIL_581')?.cards.map((c) => c.id),
    ['ELE_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('ICC_801')?.cards.map((c) => c.id),
    ['SHD_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('UNG_913')?.cards.map((c) => c.id),
    ['C1_A'],
  );
  assert.equal(tracker.dynamicRelated('CS2_029'), null);
});

test('dynamicRelated: Crystology / Holy Eggbearer 按 attack 过滤', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [108, 109, 110, 101] })), null);
  assert.deepEqual(
    tracker.dynamicRelated('BOT_909')?.cards.map((c) => c.id),
    ['ATK1_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DINO_411')?.cards.map((c) => c.id),
    ['ATK0_A'],
  );
});

test('dynamicRelated: Sense Demons 只列剩余恶魔随从', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(tracker.importDeck(makeCode({ heroes: [930], x1: [101, 111] })), null);
  assert.deepEqual(
    tracker.dynamicRelated('EX1_317')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('VAN_EX1_317')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
});

test('dynamicRelated: Ice Fishing / Parrot / Recruits / Storm Chaser / Ursatron', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(
    tracker.importDeck(
      makeCode({ heroes: [930], x1: [101, 102, 103, 106, 111, 112, 113, 114, 115, 116, 117] }),
    ),
    null,
  );
  assert.deepEqual(
    tracker.dynamicRelated('ICC_089')?.cards.map((c) => c.id),
    ['MUR_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('CORE_ICC_089')?.cards.map((c) => c.id),
    ['MUR_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('NEW1_016')?.cards.map((c) => c.id),
    ['PIR_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('CFM_905')?.cards.map((c) => c.id),
    ['C1_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('ULD_726')?.cards.map((c) => c.id),
    ['SEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TRL_244')?.cards.map((c) => c.id),
    ['BEA_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DAL_604')?.cards.map((c) => c.id),
    ['MEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('BOT_291')?.cards.map((c) => c.id),
    ['SPL5_A'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('ICC_415')
      ?.cards.map((c) => c.id)
      .sort(),
    ['MIN_A', 'C1_A', 'MUR_A', 'PIR_A', 'MEC_A', 'BEA_A', 'DEM_A'].sort(),
  );
  assert.deepEqual(
    tracker.dynamicRelated('CS3_015')?.cards.map((c) => c.id),
    ['BEA_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('LEG_CS3_015')?.cards.map((c) => c.id),
    ['BEA_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('WON_028')?.cards.map((c) => c.id),
    ['BEA_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('TOY_884')?.cards.map((c) => c.id),
    ['DEM_A'],
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('UNG_029')
      ?.cards.map((c) => c.id)
      .sort(),
    ['SEC_A', 'SPL_A', 'SPL4_A', 'SPL5_A'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('JAIL_882')
      ?.cards.map((c) => c.id)
      .sort(),
    ['SEC_A', 'SPL_A', 'SPL4_A', 'SPL5_A'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('LEG_RLK_224')
      ?.cards.map((c) => c.id)
      .sort(),
    ['SEC_A', 'SPL_A', 'SPL4_A', 'SPL5_A'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('DAL_059')
      ?.cards.map((c) => c.id)
      .sort(),
    ['BEA_A', 'C1_A', 'DEM_A', 'MEC_A', 'MIN_A', 'MUR_A', 'PIR_A'].sort(),
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('DMF_516')
      ?.cards.map((c) => c.id)
      .sort(),
    [
      'BEA_A',
      'C1_A',
      'DEM_A',
      'MEC_A',
      'MIN_A',
      'MUR_A',
      'PIR_A',
      'SEC_A',
      'SPL_A',
      'SPL4_A',
      'SPL5_A',
    ].sort(),
  );
});

test('dynamicRelated: 武器 / 突袭 / 亡语 / 流放 / 连击 / 1 血', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(
    tracker.importDeck(
      makeCode({ heroes: [930], x1: [101, 102, 103, 118, 119, 120, 121, 122, 123, 124] }),
    ),
    null,
  );
  assert.deepEqual(
    tracker.dynamicRelated('LOOT_033')?.cards.map((c) => c.id),
    ['WEAP_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('ICC_281')?.cards.map((c) => c.id),
    ['WEAP_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GIL_580')?.cards.map((c) => c.id),
    ['RUSH_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DRG_010')?.cards.map((c) => c.id),
    ['RUSH_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('BOT_509')?.cards.map((c) => c.id),
    ['DR_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DRG_031')?.cards.map((c) => c.id),
    ['DR_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('SCH_422')?.cards.map((c) => c.id),
    ['OC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('GIL_557')?.cards.map((c) => c.id),
    ['COMBO_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('ULD_438')?.cards.map((c) => c.id),
    ['HP1_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('DAL_372')?.cards.map((c) => c.id),
    ['OC_A', 'COMBO_A', 'SPL_A', 'SEC_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('BOT_573')?.cards.map((c) => c.id),
    ['SEC_A'],
  );
});

test('dynamicRelated: Countess 并集 / Myra 剩余全库 / Dread Raptor 费用上限 / 有种族', () => {
  const tracker = new Tracker(makeDb(), () => defaultSettings('zh-CN'));
  assert.equal(
    tracker.importDeck(makeCode({ heroes: [930], x1: [101, 102, 121, 122, 125, 126, 127] })),
    null,
  );
  assert.deepEqual(
    tracker
      .dynamicRelated('GIL_578')
      ?.cards.map((c) => c.id)
      .sort(),
    ['DR_HI', 'DR_M', 'LS_A', 'RUSH_M'].sort(),
  );
  const myra = tracker.dynamicRelated('BOT_242');
  assert.ok(myra && myra.kind === 'drawpool');
  assert.ok(myra.cards.map((c) => c.id).includes('MIN_A'));
  assert.ok(myra.cards.map((c) => c.id).includes('SPL_A'));
  assert.deepEqual(
    tracker.dynamicRelated('TLC_432')?.cards.map((c) => c.id),
    ['DR_M'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('KAR_061')?.cards.map((c) => c.id),
    ['DRAG_A'],
  );
  assert.deepEqual(
    tracker.dynamicRelated('VAC_528')?.cards.map((c) => c.id),
    ['DRAG_A'],
  );
});
