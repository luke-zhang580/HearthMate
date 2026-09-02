import test from 'node:test';
import assert from 'node:assert/strict';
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
} from '../hs/specialCounters';

test('defaultCounterModes: 31 项双方均为 auto', () => {
  const modes = defaultCounterModes();
  assert.equal(SPECIAL_COUNTER_IDS.length, 31);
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
  assert.equal(bgPoolRemaining(3), 13);
  assert.equal(bgPoolRemaining(20), 0);
  assert.equal(bgPoolCopiesForTier(1), 16);
  assert.equal(bgPoolCopiesForTier(2), 15);
  assert.equal(bgPoolCopiesForTier(3), 13);
  assert.equal(bgPoolCopiesForTier(4), 11);
  assert.equal(bgPoolCopiesForTier(5), 9);
  assert.equal(bgPoolCopiesForTier(6), 7);
  assert.equal(bgPoolCopiesForTier(7), BG_POOL_DEFAULT_COPIES, '未知 tier 回退默认份数');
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
  const block = app.match(/const COUNTER_MODE_IDS = \[([\s\S]*?)\] as const/);
  assert.ok(block, 'app.ts 缺少 COUNTER_MODE_IDS');
  const uiIds = [...block[1]!.matchAll(/'([^']+)'/g)].map((m) => m[1]);
  assert.deepEqual(uiIds, [...SPECIAL_COUNTER_IDS]);
  for (const id of SPECIAL_COUNTER_IDS) {
    assert.match(overlay, new RegExp(`counterVis\\(\\s*'${id}'`));
  }
});
