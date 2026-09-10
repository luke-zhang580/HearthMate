import test from 'node:test';
import assert from 'node:assert/strict';
import * as shared from '../../shared/counters.js';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  ABYSSAL_COUNTER_CARDS,
  ABYSSAL_CURSE_TOKENS,
  CORPSE_COUNTER_CARDS,
  CTHUN_COUNTER_CARDS,
  CTHUN_SHATTERED_COUNTER_CARDS,
  defaultCounterModes,
  DRAGON_COUNTER_CARDS,
  EXCAVATE_COUNTER_CARDS,
  GALAKROND_COUNTER_CARDS,
  JADE_COUNTER_CARDS,
  LIBRAM_CARDS,
  LIBRAM_COUNTER_CARDS,
  POGO_COUNTER_CARDS,
  RELIC_CARDS,
  RELIC_COUNTER_CARDS,
  SCHOOL_COUNTER_CARDS,
  WATCH_POST_CARDS,
  WATCH_POST_COUNTER_CARDS,
  countPlayedAgainst,
  countPlayedWithMechanic,
  countPlayedSpellSchool,
  countInPlayWithMechanic,
  cthunPiecesCount,
  bgPoolBaseId,
  bgPoolRemaining,
  bgPoolCopiesForTier,
  BG_POOL_DEFAULT_COPIES,
  titanAbilitiesUsed,
  idsTouchCounter,
  sanitizeCounterModes,
  shouldShowCounter,
  counterVisSelectValue,
  SPECIAL_COUNTER_IDS,
  PLAYER_COUNTER_TAGS,
  cardHasMechanic,
  cardIsElemental,
  uniqueMinionRaces,
  countPlayedWithType,
  countPlayedOtherClass,
  countDiedAgainst,
  countHandWithRace,
  libramReductionTotal,
  elementalStreakDisplay,
  ceaselessEvents,
  ceaselessCost,
  sumCounts,
  TREANT_TOKEN_IDS,
  LIBRAM_REDUCTION_COUNTER_CARDS,
  SPELLS_PLAYED_COUNTER_CARDS,
  HERO_ATTACK_COUNTER_CARDS,
} from '../hs/specialCounters';

test('defaultCounterModes: 54 项双方均为 auto', () => {
  const modes = defaultCounterModes();
  assert.equal(SPECIAL_COUNTER_IDS.length, 54);
  assert.ok(SPECIAL_COUNTER_IDS.includes('classPlayed'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('cthun'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('jade'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('galakrond'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('abyssalCurse'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('imbue'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('starship'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('secrets'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('holy'));
  assert.ok(SPECIAL_COUNTER_IDS.includes('starshipPieces'));
  for (const id of SPECIAL_COUNTER_IDS) {
    assert.deepEqual(modes[id], { mine: 'auto', opp: 'auto' });
  }
});

test('sanitizeCounterModes: 非法键/值丢弃，合法覆盖', () => {
  assert.equal(sanitizeCounterModes(null), undefined);
  assert.equal(sanitizeCounterModes([]), undefined);
  const out = sanitizeCounterModes({
    corpses: { mine: 'always', opp: 'never' },
    nosuch: { mine: 'always', opp: 'always' },
    dragons: { mine: 'maybe', opp: 'always' },
    fatigue: { mine: 'never' },
  });
  assert.ok(out);
  assert.deepEqual(out.corpses, { mine: 'always', opp: 'never' });
  assert.deepEqual(out.dragons, { mine: 'auto', opp: 'always' });
  assert.deepEqual(out.fatigue, { mine: 'never', opp: 'auto' });
  assert.deepEqual(out.played, { mine: 'auto', opp: 'auto' });
});

test('shouldShowCounter: never 压过 auto；always 显示 0', () => {
  assert.equal(shouldShowCounter('never', true), false);
  assert.equal(shouldShowCounter('always', false), true);
  assert.equal(shouldShowCounter('auto', false), false);
  assert.equal(shouldShowCounter('auto', true), true);
  assert.equal(shouldShowCounter(undefined, true), true);
  assert.equal(counterVisSelectValue('always'), 'always');
  assert.equal(counterVisSelectValue('never'), 'never');
  assert.equal(counterVisSelectValue('foo'), 'auto');
});

test('idsTouchCounter: CORE_ 归一化；挖掘白名单不含 Excavated Evil', () => {
  assert.equal(idsTouchCounter(['CORE_TOY_385'], DRAGON_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['ONY_005'], DRAGON_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['TST_DRAGON'], DRAGON_COUNTER_CARDS), false);
  assert.equal(idsTouchCounter(['WW_001', 'DEEP_033'], EXCAVATE_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['LOE_111', 'TSC_911'], EXCAVATE_COUNTER_CARDS), false);
  assert.equal(EXCAVATE_COUNTER_CARDS.has('WW_003'), false, 'Bounty Board 只减费，不进层级白名单');
  assert.equal(idsTouchCounter(['END_005'], CORPSE_COUNTER_CARDS), true);
  assert.equal(
    idsTouchCounter(['RLK_035'], CORPSE_COUNTER_CARDS),
    false,
    'DK 尸体卡走职业 Auto，不进非 DK 白名单',
  );
  assert.equal(idsTouchCounter(['DED_524', 'CORE_TTN_071'], SCHOOL_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['CS2_029'], SCHOOL_COUNTER_CARDS), false);
});

test('PLAYER_COUNTER_TAGS 含过载；mechanic/race 判定', () => {
  assert.equal(PLAYER_COUNTER_TAGS.OVERLOAD_OWED, 'overloadOwed');
  assert.equal(PLAYER_COUNTER_TAGS.OVERLOAD_LOCKED, 'overloadLocked');
  assert.equal(PLAYER_COUNTER_TAGS.NUM_TIMES_HERO_POWER_USED_THIS_GAME, 'heroPower');
  assert.equal(PLAYER_COUNTER_TAGS.JADE_GOLEM, 'jade');
  assert.equal(PLAYER_COUNTER_TAGS.INVOKE_COUNTER, 'invoke');
  assert.equal(PLAYER_COUNTER_TAGS.CTHUN_ATTACK_BUFF, 'cthunAtk');
  assert.equal(PLAYER_COUNTER_TAGS.CTHUN_HEALTH_BUFF, 'cthunHp');
  assert.equal(PLAYER_COUNTER_TAGS.PLAYED_CTHUN_EYE, 'cthunEye');
  assert.equal(PLAYER_COUNTER_TAGS.IMBUES_THIS_GAME, 'imbue');
  assert.equal(PLAYER_COUNTER_TAGS.STARSHIP_LAUNCH_COST_DISCOUNT, 'starship');
  assert.equal(cardHasMechanic({ mechanics: ['OVERLOAD'] }, 'overload'), true);
  assert.equal(cardHasMechanic({ mechanics: ['TAUNT'] }, 'OVERLOAD'), false);
  assert.equal(cardIsElemental({ races: ['ELEMENTAL'] }), true);
  assert.equal(cardIsElemental({ races: ['DRAGON'] }), false);
  assert.deepEqual(
    uniqueMinionRaces(['A', 'B', 'C', 'D'], (id) => {
      if (id === 'A') return { type: 'MINION', races: ['BEAST', 'DRAGON'] };
      if (id === 'B') return { type: 'MINION', races: ['BEAST'] };
      if (id === 'C') return { type: 'SPELL', races: ['ELEMENTAL'] };
      return { type: 'MINION', races: ['ALL'] };
    }),
    ['BEAST', 'DRAGON'],
  );
});

test('克苏恩/青玉那串：白名单、CORE_ 归一化、碎片计数', () => {
  assert.equal(idsTouchCounter(['CORE_OG_280'], CTHUN_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['OG_337'], CTHUN_COUNTER_CARDS), false, '独眼恐魔不是教团');
  assert.equal(idsTouchCounter(['DMF_254'], CTHUN_COUNTER_CARDS), false);
  assert.equal(idsTouchCounter(['DMF_254'], CTHUN_SHATTERED_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['CFM_602', 'WON_136'], JADE_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['DRG_600t3', 'DRG_099'], GALAKROND_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['CORE_BOT_283'], POGO_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['BGS_028'], POGO_COUNTER_CARDS), false, '战棋弹跳不进构筑计数');
  assert.equal(idsTouchCounter(['BAR_074'], WATCH_POST_CARDS), true);
  assert.equal(WATCH_POST_CARDS.has('BAR_077'), false, '卡戈尔只进 Auto 不计入岗哨次数');
  assert.equal(idsTouchCounter(['BAR_077'], WATCH_POST_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['BT_025', 'GDB_138'], LIBRAM_CARDS), true);
  assert.equal(LIBRAM_CARDS.has('BT_334'), false);
  assert.equal(idsTouchCounter(['BT_334'], LIBRAM_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['REV_508', 'CORE_REV_834'], RELIC_CARDS), true);
  assert.equal(idsTouchCounter(['REV_937'], RELIC_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['TSC_955'], ABYSSAL_COUNTER_CARDS), true);
  assert.equal(idsTouchCounter(['TSC_955t'], ABYSSAL_CURSE_TOKENS), true);
  assert.equal(cthunPiecesCount(1, 0, 1, 1), 3);
  assert.equal(cthunPiecesCount(0, 0, 0, 0), 0);
  const played = new Map([
    ['BOT_283', 2],
    ['CORE_BOT_283', 1],
    ['CS2_029', 4],
  ]);
  assert.equal(countPlayedAgainst(played, POGO_COUNTER_CARDS), 3);
  assert.equal(countPlayedAgainst(['BAR_074', 'BAR_075', 'CS2_029'], WATCH_POST_CARDS), 2);
  const byId = (id: string) => {
    if (id === 'EX1_130' || id === 'CORE_EX1_130') return { mechanics: ['SECRET'] };
    if (id === 'CS2_089') return { type: 'SPELL', spellSchool: 'HOLY' };
    if (id === 'SC_403a') return { mechanics: ['STARSHIP'] };
    return undefined;
  };
  assert.equal(
    countPlayedWithMechanic(
      new Map([
        ['EX1_130', 1],
        ['CORE_EX1_130', 1],
      ]),
      'SECRET',
      byId,
    ),
    2,
  );
  assert.equal(
    countPlayedSpellSchool(
      new Map([
        ['CS2_089', 2],
        ['CS2_029', 1],
      ]),
      'HOLY',
      byId,
    ),
    2,
  );
  assert.equal(
    countInPlayWithMechanic(
      [
        { controller: 1, cardId: 'SC_403a' },
        { controller: 2, cardId: 'SC_403a' },
        { controller: 1, cardId: 'CS2_120' },
      ],
      1,
      'STARSHIP',
      byId,
    ),
    1,
  );
  assert.equal(bgPoolBaseId('BG26_001_G'), 'BG26_001');
  // B-25：T1 现行 15 份（2019 上线时才是 16），T7 = 5 份；表外等级不再回退 T1 口径
  assert.equal(bgPoolRemaining(3, BG_POOL_DEFAULT_COPIES), 12);
  assert.equal(bgPoolRemaining(20, BG_POOL_DEFAULT_COPIES), 0);
  assert.equal(bgPoolCopiesForTier(1), 15);
  assert.equal(bgPoolCopiesForTier(2), 15);
  assert.equal(bgPoolCopiesForTier(3), 13);
  assert.equal(bgPoolCopiesForTier(4), 11);
  assert.equal(bgPoolCopiesForTier(5), 9);
  assert.equal(bgPoolCopiesForTier(6), 7);
  assert.equal(bgPoolCopiesForTier(7), 5, 'T7 入表，不再回退默认份数');
  assert.equal(bgPoolCopiesForTier(8), undefined, '表外等级不猜');
  assert.equal(bgPoolCopiesForTier(undefined), BG_POOL_DEFAULT_COPIES);
  assert.equal(bgPoolRemaining(2, bgPoolCopiesForTier(6)), 5);
  assert.equal(titanAbilitiesUsed(1, 0, 1), 2);
});

test('SPECIAL_COUNTER_IDS 与设置页 / overlay counterVis 同表', () => {
  const app = fs.readFileSync(path.resolve(__dirname, '../../../src/renderer/src/app.ts'), 'utf8');
  const overlay = [
    fs.readFileSync(path.resolve(__dirname, '../../../src/renderer/src/overlay.ts'), 'utf8'),
    fs.readFileSync(path.resolve(__dirname, '../../../src/renderer/src/overlayHud.ts'), 'utf8'),
  ].join('\n');
  // R-16：设置页不再手抄 id 表，直接 import src/shared/counters.SPECIAL_COUNTER_IDS（单源）
  assert.match(
    app,
    /\bSPECIAL_COUNTER_IDS,?\s*[\s\S]{0,200}?from '\.\.\/\.\.\/shared\/counters\.js'/,
  );
  assert.match(app, /const COUNTER_MODE_IDS = SPECIAL_COUNTER_IDS;/);
  assert.doesNotMatch(app, /const COUNTER_MODE_IDS = \[/);
  for (const id of SPECIAL_COUNTER_IDS) {
    // 徽章表驱动后每个 id 以 `id: 'x'` 字面量或 cardCounter('x')/synergyCounter('x') 工厂登记（旧式 counterVis('x') 直调同样接受）
    assert.match(overlay, new RegExp(`(?:counterVis\\(\\s*|\\bid:\\s*|Counter\\(\\s*)'${id}'`));
  }
});

test('2026-09 扩充：新计数器 id 入表，OVERLOAD_THIS_GAME 标签映射', () => {
  for (const id of [
    'spellsPlayed',
    'combo',
    'otherClass',
    'shuffled',
    'discovers',
    'heroAttacks',
    'elementalStreak',
    'locationsUsed',
    'damageOnTurn',
    'dragonsSummoned',
    'piratesSummoned',
    'treants',
    'treantsDead',
    'earthenGolem',
    'volatileSkeleton',
    'elwynnBoar',
    'chaoticTendril',
    'ceaseless',
    'dragonsInHand',
    'notInDeck',
    'overloadGame',
    'spellMana',
    'libramReduction',
  ] as const) {
    assert.ok(SPECIAL_COUNTER_IDS.includes(id), id);
  }
  assert.equal(PLAYER_COUNTER_TAGS.OVERLOAD_THIS_GAME, 'overloadGame');
  assert.ok(TREANT_TOKEN_IDS.has('EX1_158t') && TREANT_TOKEN_IDS.has('TTN_950t2'));
  assert.ok(
    LIBRAM_REDUCTION_COUNTER_CARDS.has('BT_020') && LIBRAM_REDUCTION_COUNTER_CARDS.has('BT_025'),
  );
  assert.ok(SPELLS_PLAYED_COUNTER_CARDS.has('OG_134') && HERO_ATTACK_COUNTER_CARDS.has('RLK_825'));
});

test('2026-09 扩充：计数助手函数', () => {
  const db: Record<
    string,
    { type?: string; cardClass?: string; classes?: string[]; races?: string[] }
  > = {
    FIRE: { type: 'SPELL', cardClass: 'MAGE' },
    EXEC: { type: 'SPELL', cardClass: 'WARRIOR' },
    NEUT: { type: 'MINION', cardClass: 'NEUTRAL' },
    DUAL: { type: 'MINION', cardClass: 'MAGE', classes: ['MAGE', 'ROGUE'] },
    ROGUE_ONLY: { type: 'MINION', classes: ['ROGUE'] },
    DRAGON: { type: 'MINION', races: ['DRAGON'] },
  };
  const lookup = (id: string) => db[id.replace(/^CORE_/, '')];
  const played = new Map([
    ['FIRE', 2],
    ['CORE_EXEC', 1],
    ['NEUT', 3],
    ['DUAL', 1],
    ['ROGUE_ONLY', 1],
  ]);
  assert.equal(countPlayedWithType(played, 'SPELL', lookup), 3);
  assert.equal(countPlayedWithType(['FIRE', 'NEUT'], 'MINION', lookup), 1);
  assert.equal(
    countPlayedOtherClass(played, 'MAGE', lookup),
    2,
    '斩杀 + 纯潜行者；中立与含本职业的双职业不计',
  );
  assert.equal(countPlayedOtherClass(played, undefined, lookup), 0, '本方职业未知不下结论');
  assert.equal(countPlayedOtherClass(['ROGUE_ONLY', 'NEUT'], 'ROGUE', lookup), 0);

  const grave = [
    { cardId: 'CORE_REV_845', count: 2, kind: 'died' },
    { cardId: 'REV_845', count: 1, kind: 'discarded' },
    { cardId: 'SW_075', count: 3, kind: 'died' },
  ];
  assert.equal(countDiedAgainst(grave, new Set(['REV_845'])), 2, '只计 died，CORE_ 归一');
  assert.equal(countDiedAgainst(grave, new Set(['SW_075'])), 3);

  assert.equal(countHandWithRace(['DRAGON', undefined, 'NEUT', 'DRAGON'], 'DRAGON', lookup), 2);

  assert.equal(
    libramReductionTotal(
      new Map([
        ['BT_020', 2],
        ['CORE_BT_026', 1],
        ['GDB_721', 1],
        ['FIRE', 5],
      ]),
      [
        { cardId: 'GDB_721', count: 1, kind: 'died' },
        { cardId: 'GDB_726', count: 1, kind: 'discarded' },
        // 武器从场上进墓地记 died（trackerCs.collectGrave）：斩星巨刃亡语 +1（C-02）
        { cardId: 'CORE_GDB_726', count: 2, kind: 'died' },
      ],
    ),
    2 + 2 + 1 + 1 + 2,
    '打出 2+2+1；旅行者亡语 1；斩星巨刃被摧毁两次亡语 2；弃掉的斩星巨刃不计',
  );
  assert.equal(elementalStreakDisplay(2, 0), 2);
  assert.equal(elementalStreakDisplay(2, 1), 3);
  assert.equal(elementalStreakDisplay(-1, 0), 0);
  assert.equal(
    ceaselessEvents({ myPlayed: 3, oppPlayed: 2, myDrawn: 4, oppDrawn: 1, myDied: 2, oppDied: 0 }),
    12,
  );
  assert.equal(ceaselessCost(12), 88);
  assert.equal(ceaselessCost(150), 0);
  assert.equal(
    sumCounts(
      new Map([
        ['a', 2],
        ['b', 3],
      ]),
    ),
    5,
  );
});

test('shared/counters 是三态显示 / 侧可用性的唯一实现（C-04 / C-20 / C-22）', () => {
  assert.equal(shared.shouldShowCounter, shouldShowCounter, 'specialCounters 只转发 shared 的实现');
  assert.equal(shared.counterVisSelectValue, counterVisSelectValue);
  // 数组即联合类型定义源：默认模式表键集 = 数组
  assert.deepEqual(Object.keys(defaultCounterModes()), [...SPECIAL_COUNTER_IDS]);
  // singleton 与对手侧不可得都只有我方一份；设置页 / 悬浮层共用同一判定
  assert.equal(shared.counterSideAvailable('ceaseless', 'mine'), true);
  assert.equal(shared.counterSideAvailable('ceaseless', 'opp'), false);
  for (const id of ['discovers', 'dragonsInHand'] as const) {
    assert.equal(shared.counterSideAvailable(id, 'opp'), false, id);
    assert.equal(shared.counterSideAvailable(id, 'mine'), true, id);
  }
  assert.equal(shared.counterSideAvailable('spells', 'opp'), true);
  // 对手抽牌张数可得（overlayHud 照常渲染 oppCardsDrawn 徽章），只有身份不可知
  assert.equal(shared.counterSideAvailable('drawn', 'opp'), true);
  for (const id of shared.SINGLETON_COUNTER_IDS) assert.ok(SPECIAL_COUNTER_IDS.includes(id));
  for (const id of shared.OPP_UNAVAILABLE_COUNTER_IDS) assert.ok(SPECIAL_COUNTER_IDS.includes(id));
  // 源码锁（第二波 O-03/C-22）：渲染层不再有 singleton / oppUnavailable 手抄标记，
  // 悬浮层与设置页都 import shared/counters 的判定，两边不可能再脱节。
  const hud = fs.readFileSync(
    path.resolve(__dirname, '../../../src/renderer/src/overlayHud.ts'),
    'utf8',
  );
  const app = fs.readFileSync(path.resolve(__dirname, '../../../src/renderer/src/app.ts'), 'utf8');
  for (const [name, src] of [
    ['overlayHud.ts', hud],
    ['app.ts', app],
  ] as const) {
    assert.doesNotMatch(src, /\bsingleton: true/, `${name} 仍有 singleton 手抄标记`);
    assert.doesNotMatch(src, /\boppUnavailable: true/, `${name} 仍有 oppUnavailable 手抄标记`);
    assert.match(
      src,
      /\bcounterSideAvailable\b[\s\S]{0,200}?from '\.\.\/\.\.\/shared\/counters\.js'/,
      `${name} 未 import shared/counters.counterSideAvailable`,
    );
  }
  // 悬浮层三态显示直接调 shared.shouldShowCounter，不再手抄 never/always 分支
  assert.match(hud, /\bshouldShowCounter\b[\s\S]{0,200}?from '\.\.\/\.\.\/shared\/counters\.js'/);
  assert.match(hud, /return shouldShowCounter\(/);
  // 设置页禁用名单不再是第三份手抄字面量
  assert.doesNotMatch(app, /id === 'drawn' \|\| id === 'discovers'/);
  assert.match(app, /!counterSideAvailable\(id, 'opp'\)/);
});
