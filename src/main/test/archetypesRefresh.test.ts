import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canonicalArchetypeName,
  coreCardCandidates,
  diffArchetypes,
  draftArchetype,
  localArchetypesLite,
  majorityClass,
  normalizeArchetypeName,
  parseOverviewArchetypes,
} from '../archetypesRefresh';

test('parseOverviewArchetypes：过滤无 id/无对局量，按 totalGames 降序，winrate 按整份 payload 归一', () => {
  // D-14：单位按整份 payload 判定。全部 ≤1 → 视为比例，统一 ×100。
  const rows = parseOverviewArchetypes({
    archetypeStats: [
      { id: 3, name: 'Face Hunter', totalGames: 500, winrate: 0.54 },
      { id: 1, name: 'Void DH', totalGames: 900, winrate: 0.525 },
      { id: 2, name: 'Dead Deck', totalGames: 0 },
      { name: 'no id', totalGames: 100 },
      { id: 4, totalGames: 50 },
    ],
  });
  assert.deepEqual(
    rows.map((r) => [r.id, r.name, r.totalGames, r.winrate]),
    [
      [1, 'Void DH', 900, 52.5],
      [3, 'Face Hunter', 500, 54],
      [4, '4', 50, undefined],
    ],
  );
  assert.deepEqual(parseOverviewArchetypes(null), []);
  assert.deepEqual(parseOverviewArchetypes({ archetypeStats: 'x' }), []);
});

test('parseOverviewArchetypes：上游改用百分比后 ≤1% 的原型不再被乘 100（D-14）', () => {
  const rows = parseOverviewArchetypes({
    archetypeStats: [
      { id: 1, name: 'Big Deck', totalGames: 900, winrate: 52.5 },
      { id: 2, name: 'Fringe', totalGames: 500, winrate: 0.6 },
      { id: 3, name: 'NaN games', totalGames: Number.NaN, winrate: 50 },
    ],
  });
  assert.deepEqual(
    rows.map((r) => [r.id, r.winrate]),
    [
      [1, 52.5],
      [2, 0.6],
    ],
    '同一份 payload 里出现 >1 的值即视为已是百分比，0.6 就是 0.6%',
  );
});

test('coreCardCandidates：按每局携带份数降序、卡携带率下限、未知 id 一律丢弃', () => {
  const rows = [
    { cardId: 'AAA_1', inStartingDeck: 190 }, // 1.9/局
    { cardId: 'BBB_2', inStartingDeck: 90 }, // 0.9/局
    { cardId: 'LOW_3', inStartingDeck: 30 }, // 0.3/局 < 0.5 淘汰
    { cardId: 'GHOST', inStartingDeck: 200 }, // 未知 id 淘汰
    { cardId: 'AAA_1', inStartingDeck: 10 }, // 同卡合并 → 2.0/局
  ];
  const exists = (id: string): boolean => id !== 'GHOST';
  assert.deepEqual(coreCardCandidates(rows, 100, exists), [
    { id: 'AAA_1', perGame: 2 },
    { id: 'BBB_2', perGame: 0.9 },
  ]);
  assert.deepEqual(coreCardCandidates(rows, 0, exists), []);
  assert.deepEqual(coreCardCandidates(rows, 100, exists, { limit: 1 }), [
    { id: 'AAA_1', perGame: 2 },
  ]);
});

test('majorityClass：忽略中立与未知；并列不猜返回 null', () => {
  const classOf = (id: string): string | undefined =>
    ({ a: 'MAGE', b: 'MAGE', c: 'HUNTER', n: 'NEUTRAL' })[id];
  assert.equal(majorityClass(['a', 'b', 'c', 'n'], classOf), 'MAGE');
  assert.equal(majorityClass(['a', 'c'], classOf), null);
  assert.equal(majorityClass(['n', 'unknown'], classOf), null);
});

test('localArchetypesLite：兼容 v3 字符串/对象混排 coreCards，坏条目跳过', () => {
  const lite = localArchetypesLite({
    archetypes: [
      {
        id: 'x-1',
        klass: 'MAGE',
        name: { zh: '法', en: 'Some Mage' },
        coreCards: ['A', { id: 'B', weight: 2 }, { weight: 3 }, 7],
        cloudId: 10,
        cloudIds: [10, 11, 11, -1, '12'],
      },
      { name: { en: 'no id' } },
      null,
    ],
  });
  assert.deepEqual(lite, [
    {
      id: 'x-1',
      klass: 'MAGE',
      nameEn: 'Some Mage',
      coreCards: ['A', 'B'],
      cloudId: 10,
      cloudIds: [10, 11],
    },
  ]);
});

test('canonicalArchetypeName：缩写展开与词序无关，展开表外不乱合并', () => {
  assert.equal(canonicalArchetypeName('Void Demon Hunter'), canonicalArchetypeName('void-dh'));
  assert.equal(canonicalArchetypeName('Egg Death Knight'), canonicalArchetypeName('egg-dk'));
  assert.equal(canonicalArchetypeName('Herald Warlock'), canonicalArchetypeName('heraldlock'));
  assert.equal(canonicalArchetypeName('XL Rafaam Warlock'), canonicalArchetypeName('rafaamlock'));
  assert.notEqual(canonicalArchetypeName('Pirate Warrior'), canonicalArchetypeName('Pure Paladin'));
});

test('diffArchetypes：cloudId 精确匹配与核心卡重叠兜底优先于名字启发式', () => {
  const cloud = [
    { id: 1, name: 'totally-different-slug', totalGames: 900 },
    { id: 2, name: 'another-slug', totalGames: 500 },
    { id: 3, name: 'new-deck', totalGames: 300 },
  ];
  const local = [
    { id: 'l-a', nameEn: 'Whatever Name', coreCards: ['X'], cloudId: 1 },
    { id: 'l-b', nameEn: 'No Match Name', coreCards: ['C1', 'C2', 'C3', 'C4'] },
    { id: 'l-c', nameEn: 'Really Old', coreCards: ['Z'] },
  ];
  const overlap = new Map<number, string[]>([[2, ['C1', 'C2', 'C3', 'OTHER']]]);
  const report = diffArchetypes(local, cloud, () => true, overlap);
  // l-a 走 cloudId、l-b 走重叠≥3 → 都不算过期；l-c 无线索 → 过期
  assert.deepEqual(
    report.likelyStale.map((s) => s.id),
    ['l-c'],
  );
  // 云端 1、2 已被匹配，只有 3 报缺失
  assert.deepEqual(
    report.missingLocally.map((m) => m.cloudId),
    [3],
  );
});

test('diffArchetypes：一个本地同核条目可显式覆盖多个云端变体', () => {
  const cloud = [
    { id: 10, name: 'base-deck', totalGames: 900 },
    { id: 11, name: 'sneaky-variant', totalGames: 800 },
    { id: 12, name: 'actually-new', totalGames: 700 },
  ];
  const local = [
    {
      id: 'merged-local',
      nameEn: 'Merged Deck',
      coreCards: ['A', 'B'],
      cloudId: 10,
      cloudIds: [10, 11],
    },
  ];

  const report = diffArchetypes(local, cloud, () => true);

  assert.deepEqual(report.likelyStale, []);
  assert.deepEqual(
    report.missingLocally.map((item) => item.cloudId),
    [12],
  );
});

test('diffArchetypes：名字归一化比对给出过期/缺失/未知核心卡三类报告', () => {
  const local = [
    { id: 'l-face', nameEn: 'Face Hunter', coreCards: ['A', 'GHOST'] },
    { id: 'l-old', nameEn: 'Old Combo', coreCards: ['B'] },
  ];
  const cloud = [
    { id: 1, name: 'face-hunter', totalGames: 900 },
    { id: 2, name: 'New Aggro', totalGames: 500 },
  ];
  const report = diffArchetypes(local, cloud, (id) => id !== 'GHOST');
  assert.deepEqual(report.likelyStale, [{ id: 'l-old', nameEn: 'Old Combo' }]);
  assert.deepEqual(report.missingLocally, [{ cloudId: 2, name: 'New Aggro', totalGames: 500 }]);
  assert.deepEqual(report.unknownCoreCards, [{ archetypeId: 'l-face', cardId: 'GHOST' }]);
  assert.equal(normalizeArchetypeName('Face-Hunter!'), 'facehunter');
});

test('draftArchetype：职业取核心卡多数，zh 先复制 en，附云端样本量', () => {
  const draft = draftArchetype(
    { id: 9, name: 'Void DH', totalGames: 800, winrate: 52.1 },
    [
      { id: 'DH_1', perGame: 1.9 },
      { id: 'NEU_1', perGame: 1.2 },
    ],
    {
      classOf: (id) => (id === 'DH_1' ? 'DEMONHUNTER' : 'NEUTRAL'),
      nameEn: (id) => `en:${id}`,
      nameZh: (id) => `zh:${id}`,
    },
  );
  assert.equal(draft.id, 'draft-voiddh');
  assert.equal(draft.klass, 'DEMONHUNTER');
  assert.deepEqual(draft.name, { zh: 'Void DH', en: 'Void DH' });
  assert.equal(draft.minMatches, 2);
  assert.deepEqual(draft.cloud, { archetypeId: 9, totalGames: 800, winrate: 52.1 });
  assert.deepEqual(draft.coreCards[0], {
    id: 'DH_1',
    perGame: 1.9,
    nameEn: 'en:DH_1',
    nameZh: 'zh:DH_1',
  });
});
