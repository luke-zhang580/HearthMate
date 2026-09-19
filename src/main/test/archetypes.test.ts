import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  Archetype,
  ArchetypeDb,
  ARCHETYPE_CONFIDENCE_GATE,
  SINGLE_HIT_MIN_WEIGHT,
  archetypeCardId,
  archetypeCardWeight,
  normalizeCardId,
  lookupArchetypeStat,
  archetypePatchNumber,
  archetypesStale,
} from '../archetypes';

/** 匹配逻辑用的合成样例（v2 旧格式：纯字符串 coreCards；卡 id 取自 2026 现行系列，含义不重要，只测逻辑） */
const sample: Archetype[] = [
  {
    id: 'mage-a',
    klass: 'MAGE',
    name: { zh: '法师A', en: 'Mage A' },
    coreCards: ['MEND_501', 'MEND_504', 'MEND_502'],
    minMatches: 2,
  },
  {
    id: 'mage-b',
    klass: 'MAGE',
    name: { zh: '法师B', en: 'Mage B' },
    coreCards: ['MEND_501', 'MEND_504', 'MEND_502', 'TLC_460', 'MEND_505'],
    minMatches: 2,
  },
  {
    id: 'hunter-a',
    klass: 'HUNTER',
    name: { zh: '猎人A', en: 'Hunter A' },
    coreCards: ['JAIL_881', 'JAIL_879'],
    minMatches: 2,
  },
];

test('normalizeCardId strips CORE_ prefix', () => {
  assert.equal(normalizeCardId('CORE_BAR_801'), 'BAR_801');
  assert.equal(normalizeCardId('BAR_801'), 'BAR_801');
  assert.deepEqual(lookupArchetypeStat('Secret Mage', { 'secret mage': { wr: 55 } }), { wr: 55 });
  assert.deepEqual(lookupArchetypeStat('Secret Mage', { 'secret-mage': { wr: 60 } }), { wr: 60 });
  assert.equal(lookupArchetypeStat('', { a: 1 }), undefined);
});

test('archetypeCardId / archetypeCardWeight：兼容 v2 字符串与 v3 对象', () => {
  assert.equal(archetypeCardId('JAIL_732'), 'JAIL_732');
  assert.equal(archetypeCardId({ id: 'JAIL_732', weight: 2 }), 'JAIL_732');
  assert.equal(archetypeCardWeight('JAIL_732'), 1);
  assert.equal(archetypeCardWeight({ id: 'JAIL_732' }), 1);
  assert.equal(archetypeCardWeight({ id: 'JAIL_732', weight: 2 }), 2);
});

test('loadFromFiles reads temp archetypes.json', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-'));
  const file = path.join(dir, 'archetypes.json');
  fs.writeFileSync(file, JSON.stringify({ version: 2, archetypes: sample }), 'utf8');
  const db = new ArchetypeDb();
  db.loadFromFiles([path.join(dir, 'missing.json'), file]);
  const hit = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.name, '法师A');
  assert.equal(hit!.matchedCount, 2);
  assert.ok(hit!.core?.some((c) => c.cardId === 'MEND_501' && c.seen));
  assert.ok(hit!.core?.some((c) => c.cardId === 'MEND_502' && !c.seen));
});

test('loadFromFiles skips missing and corrupt files', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-'));
  const bad = path.join(dir, 'bad.json');
  const good = path.join(dir, 'good.json');
  fs.writeFileSync(bad, '{not json', 'utf8');
  fs.writeFileSync(good, JSON.stringify({ version: 2, archetypes: sample }), 'utf8');
  const db = new ArchetypeDb();
  db.loadFromFiles([path.join(dir, 'nope.json'), bad, good]);
  assert.ok(db.match('HUNTER', ['JAIL_881', 'JAIL_879'], 'en'));
});

test('loadFromFiles: 空高优先级文件不遮蔽后续有效文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-empty-'));
  const empty = path.join(dir, 'empty.json');
  const good = path.join(dir, 'good.json');
  fs.writeFileSync(empty, JSON.stringify({ version: 2, archetypes: [] }));
  fs.writeFileSync(good, JSON.stringify({ version: 2, archetypes: sample }));
  const db = new ArchetypeDb();
  db.loadFromFiles([empty, good]);
  assert.equal(db.match('HUNTER', ['JAIL_881', 'JAIL_879'], 'en')?.name, 'Hunter A');
});

test('loadFromFiles: 半合法 coreCards 条目被丢弃且不会在 match 中崩溃', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-half-valid-'));
  const halfValid = path.join(dir, 'half-valid.json');
  const good = path.join(dir, 'good.json');
  fs.writeFileSync(
    halfValid,
    JSON.stringify({
      version: 2,
      archetypes: [
        {
          id: 'broken',
          klass: 'MAGE',
          name: { zh: '坏数据', en: 'Broken' },
          coreCards: ['MEND_501', 42],
          minMatches: 1,
        },
      ],
    }),
  );
  fs.writeFileSync(good, JSON.stringify({ version: 2, archetypes: sample }));
  const db = new ArchetypeDb();
  db.loadFromFiles([halfValid, good]);
  assert.doesNotThrow(() => db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh'));
  assert.equal(db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh')?.name, '法师A');
});

test('loadFromFiles: 用户覆盖文件优先于内置文件（userThenBundledJson 顺序）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-user-'));
  const userFile = path.join(dir, 'user.json');
  const bundled = path.join(dir, 'bundled.json');
  // 用户文件用 v3 带权格式，内置文件用 v2 —— 两代格式在加载链上共存
  fs.writeFileSync(
    userFile,
    JSON.stringify({
      version: 3,
      archetypes: [
        {
          id: 'user-own',
          klass: 'MAGE',
          name: { zh: '用户覆盖', en: 'User Override' },
          coreCards: [{ id: 'U_1', weight: 2 }, 'U_2'],
          minMatches: 2,
        },
      ],
    }),
  );
  fs.writeFileSync(bundled, JSON.stringify({ version: 2, archetypes: sample }));
  const db = new ArchetypeDb();
  db.loadFromFiles([userFile, bundled]);
  // 用户文件整体生效：命中用户原型，内置原型不可见
  assert.equal(db.match('MAGE', ['U_1', 'U_2'], 'zh')?.name, '用户覆盖');
  assert.equal(db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh'), null);
});

test('match filters by klass', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  assert.equal(db.match('WARRIOR', ['MEND_501', 'MEND_504'], 'en'), null);
  assert.ok(db.match('MAGE', ['MEND_501', 'MEND_504'], 'en'));
});

test('match respects minMatches threshold', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  assert.equal(db.match('MAGE', ['MEND_501'], 'zh'), null);
  const hit = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 2);
});

test('match normalizes CORE_ played ids', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  const hit = db.match('MAGE', ['CORE_MEND_501', 'CORE_MEND_504'], 'en');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 2);
  assert.equal(hit!.name, 'Mage A');
});

test('match：v2 纯字符串数据同样输出 score/confidence/ambiguous 加法字段', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  const hit = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.ok(hit);
  // 默认权重 1：score = 命中张数
  assert.equal(hit!.score, 2);
  assert.ok(hit!.confidence > 0 && hit!.confidence <= 1);
  assert.equal(typeof hit!.ambiguous, 'boolean');
});

test('权重命中：对象条目按权重计分，与字符串条目混写', () => {
  const db = new ArchetypeDb();
  db.loadFromArray([
    {
      id: 'weighted',
      klass: 'MAGE',
      name: { zh: '加权', en: 'Weighted' },
      coreCards: [{ id: 'W_1', weight: 2 }, 'W_2', 'W_3'],
      minMatches: 2,
    },
  ]);
  const hit = db.match('MAGE', ['W_1', 'W_2'], 'en');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 2);
  // 2（招牌）+ 1（默认）= 3
  assert.equal(hit!.score, 3);
  // 权重更高的组合置信度应高于两张默认权重
  const plain = db.match('MAGE', ['W_2', 'W_3'], 'en');
  assert.ok(plain);
  assert.equal(plain!.score, 2);
  assert.ok(hit!.confidence > plain!.confidence);
});

test('置信门槛：核心表过长时 2 张弱命中被拒，3 张才过线', () => {
  // 14 张默认权重核心卡：2 张命中的覆盖率过低（conf≈0.296 < 0.3），fail-close 返回 null
  const wide: Archetype = {
    id: 'wide',
    klass: 'MAGE',
    name: { zh: '宽表', en: 'Wide' },
    coreCards: Array.from({ length: 14 }, (_, i) => `WIDE_${i}`),
    minMatches: 2,
  };
  const db = new ArchetypeDb();
  db.loadFromArray([wide]);
  assert.equal(db.match('MAGE', ['WIDE_0', 'WIDE_1'], 'zh'), null);
  const three = db.match('MAGE', ['WIDE_0', 'WIDE_1', 'WIDE_2'], 'zh');
  assert.ok(three);
  assert.ok(three!.confidence >= ARCHETYPE_CONFIDENCE_GATE);
});

test('单卡原型特例：仅高权重独占签名允许单卡判定', () => {
  const mk = (weight: number | undefined): Archetype => ({
    id: 'solo',
    klass: 'HUNTER',
    name: { zh: '单卡', en: 'Solo' },
    coreCards: weight === undefined ? ['Q_1'] : [{ id: 'Q_1', weight }],
    minMatches: 1,
  });
  // 权重 3（任务卡级）：单卡即中，且置信度过门槛
  const db3 = new ArchetypeDb();
  db3.loadFromArray([mk(SINGLE_HIT_MIN_WEIGHT)]);
  const hit = db3.match('HUNTER', ['Q_1'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 1);
  assert.ok(hit!.confidence >= ARCHETYPE_CONFIDENCE_GATE);
  // 默认权重 / 权重 2：minMatches:1 也不允许单卡定论（防误标）
  const db1 = new ArchetypeDb();
  db1.loadFromArray([mk(undefined)]);
  assert.equal(db1.match('HUNTER', ['Q_1'], 'zh'), null);
  const db2 = new ArchetypeDb();
  db2.loadFromArray([mk(2)]);
  assert.equal(db2.match('HUNTER', ['Q_1'], 'zh'), null);
  // minMatches:1 的多卡原型命中 ≥2 张默认权重卡仍可判定
  const dbMulti = new ArchetypeDb();
  dbMulti.loadFromArray([
    {
      id: 'multi',
      klass: 'HUNTER',
      name: { zh: '多卡', en: 'Multi' },
      coreCards: ['Q_1', 'Q_2'],
      minMatches: 1,
    },
  ]);
  assert.equal(dbMulti.match('HUNTER', ['Q_1'], 'zh'), null);
  assert.ok(dbMulti.match('HUNTER', ['Q_1', 'Q_2'], 'zh'));
});

test('并列歧义：分差不足一张默认权重卡置 ambiguous，同分取覆盖率高者', () => {
  const db = new ArchetypeDb();
  db.loadFromArray([
    {
      id: 'short',
      klass: 'MAGE',
      name: { zh: '甲', en: 'A' },
      coreCards: ['T_1', 'T_2', 'T_3'],
      minMatches: 2,
    },
    {
      id: 'long',
      klass: 'MAGE',
      name: { zh: '乙', en: 'B' },
      coreCards: ['T_4', 'T_5', 'T_6', 'T_7'],
      minMatches: 2,
    },
  ]);
  // 同分 2:2 → ambiguous；同分取置信度（覆盖率）更高的甲
  const tied = db.match('MAGE', ['T_1', 'T_2', 'T_4', 'T_5'], 'zh');
  assert.ok(tied);
  assert.equal(tied!.name, '甲');
  assert.equal(tied!.ambiguous, true);
  // 分差恰为 1（一张默认权重卡）→ 不再歧义（边界为严格小于）
  const clear = db.match('MAGE', ['T_1', 'T_2', 'T_3', 'T_4', 'T_5'], 'zh');
  assert.ok(clear);
  assert.equal(clear!.name, '甲');
  assert.equal(clear!.score, 3);
  assert.equal(clear!.ambiguous, false);
  // 单一候选无从歧义
  const solo = db.match('MAGE', ['T_1', 'T_2'], 'zh');
  assert.ok(solo);
  assert.equal(solo!.ambiguous, false);
});

test('match：命中更多带权分更高者胜出（替代旧的 coreCards 长度并列规则）', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  // 两张命中：mage-a 与 mage-b 同分 2，取覆盖率更高（核心表更短）的 mage-a，并标记歧义
  const tied = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.equal(tied?.name, '法师A');
  assert.equal(tied?.ambiguous, true);

  // 三张共有核心全命中：同分 3，仍取覆盖率更高的 mage-a
  const three = db.match('MAGE', ['MEND_501', 'MEND_504', 'MEND_502'], 'en');
  assert.equal(three?.name, 'Mage A');
  assert.equal(three?.matchedCount, 3);

  // mage-b 多命中两张 → 分差 2 ≥ 1，明确胜出且不歧义
  const more = db.match('MAGE', ['MEND_501', 'MEND_504', 'MEND_502', 'TLC_460', 'MEND_505'], 'zh');
  assert.equal(more?.name, '法师B');
  assert.equal(more?.matchedCount, 5);
  assert.equal(more?.ambiguous, false);
});

test('excludeCards 负信号：打出即强降权，id 做 CORE_ 归一化', () => {
  const db = new ArchetypeDb();
  db.loadFromArray([
    {
      id: 'face',
      klass: 'HUNTER',
      name: { zh: '快攻', en: 'Face' },
      coreCards: ['F_1', 'F_2', 'F_3', 'F_4'],
      minMatches: 2,
      // 故意写 CORE_ 前缀：负信号 id 与打出 id 同样走归一化
      excludeCards: ['CORE_Q_1'],
    },
    {
      id: 'quest',
      klass: 'HUNTER',
      name: { zh: '任务', en: 'Quest' },
      coreCards: [{ id: 'Q_1', weight: 3 }],
      minMatches: 1,
    },
  ]);
  // 无负信号时快攻正常命中
  const clean = db.match('HUNTER', ['F_1', 'F_2'], 'zh');
  assert.equal(clean?.name, '快攻');
  assert.equal(clean?.score, 2);
  // 混入任务卡：快攻分数 2×0.25=0.5 → 置信度跌破门槛出局，任务原型无歧义胜出
  const mixed = db.match('HUNTER', ['F_1', 'F_2', 'Q_1'], 'zh');
  assert.ok(mixed);
  assert.equal(mixed!.name, '任务');
  assert.equal(mixed!.ambiguous, false);
});

test('旧 v2 JSON 格式兼容：文件仍可加载；无权重的单卡原型不再单卡命中（行为收紧锁定）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-v2-'));
  const file = path.join(dir, 'archetypes.json');
  fs.writeFileSync(
    file,
    JSON.stringify({
      version: 2,
      archetypes: [
        ...sample,
        {
          id: 'quest-old',
          klass: 'HUNTER',
          name: { zh: '旧任务', en: 'Old Quest' },
          coreCards: ['Q_OLD'],
          minMatches: 1,
        },
      ],
    }),
    'utf8',
  );
  const db = new ArchetypeDb();
  db.loadFromFiles([file]);
  // v2 多卡原型照常工作，且带上新字段
  const hit = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.score, 2);
  assert.ok(hit!.confidence > 0);
  // v2 单卡原型（默认权重 1 < 3）单卡不再判定：这是 v3 有意的防误标收紧，
  // 用户覆盖文件需给该卡标 weight ≥ 3 才能恢复单卡判定
  assert.equal(db.match('HUNTER', ['Q_OLD'], 'zh'), null);
});

test('数据校验：畸形权重 / 畸形 excludeCards / 缺 id 的条目整条丢弃', () => {
  const base = {
    klass: 'MAGE',
    name: { zh: '坏', en: 'Bad' },
    minMatches: 1,
  };
  const cases: unknown[] = [
    // 权重越界或非数
    { ...base, id: 'w0', coreCards: [{ id: 'X_1', weight: 0 }] },
    { ...base, id: 'w11', coreCards: [{ id: 'X_1', weight: 11 }] },
    { ...base, id: 'wnan', coreCards: [{ id: 'X_1', weight: Number.NaN }] },
    { ...base, id: 'wstr', coreCards: [{ id: 'X_1', weight: '3' }] },
    // 对象条目缺 id
    { ...base, id: 'noid', coreCards: [{ weight: 2 }] },
    // excludeCards 含非字符串
    { ...base, id: 'badex', coreCards: ['X_1', 'X_2'], excludeCards: [42] },
    // excludeCards 非数组
    { ...base, id: 'exobj', coreCards: ['X_1', 'X_2'], excludeCards: 'X_9' },
  ];
  for (const bad of cases) {
    const db = new ArchetypeDb();
    db.loadFromArray([bad as Archetype, sample[0]]);
    // 坏条目被丢弃：用其核心卡匹配不到；同批合法条目不受影响
    assert.equal(db.match('MAGE', ['X_1', 'X_2'], 'zh'), null);
    assert.ok(db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh'));
  }
});

/* ---------- 内置 data/archetypes.json（2026 圣甲虫年环境）的真实数据校验 ---------- */

// .test-dist/main/test → 仓库根目录/data/archetypes.json
const DATA_FILE = path.join(__dirname, '..', '..', '..', 'data', 'archetypes.json');
const KNOWN_CLASSES = new Set([
  'MAGE',
  'HUNTER',
  'WARRIOR',
  'WARLOCK',
  'PALADIN',
  'ROGUE',
  'DRUID',
  'PRIEST',
  'SHAMAN',
  'DEMONHUNTER',
  'DEATHKNIGHT',
]);

function readBuiltinArchetypes(): Archetype[] {
  const raw = JSON.parse(fs.readFileSync(DATA_FILE, 'utf8')) as { archetypes?: Archetype[] };
  assert.ok(Array.isArray(raw.archetypes), 'data/archetypes.json 应含 archetypes 数组');
  return raw.archetypes!;
}

test('内置 archetypes.json：结构合法、id 唯一、字段完整（v3 格式）', () => {
  const list = readBuiltinArchetypes();
  assert.ok(list.length >= 12, `原型数应覆盖主流环境，实际 ${list.length}`);
  assert.equal(new Set(list.map((a) => a.id)).size, list.length, 'id 应唯一');
  const idOk = (c: string): boolean => /^[A-Za-z0-9_]+$/.test(c);
  for (const a of list) {
    assert.ok(KNOWN_CLASSES.has(a.klass), `${a.id}: 未知职业码 ${a.klass}`);
    assert.ok(a.name && a.name.zh && a.name.en, `${a.id}: name.zh/en 必填`);
    assert.ok(Array.isArray(a.coreCards) && a.coreCards.length >= 1, `${a.id}: coreCards 非空`);
    for (const c of a.coreCards) {
      assert.ok(idOk(archetypeCardId(c)), `${a.id}: 核心卡 id 非法 ${JSON.stringify(c)}`);
      const w = archetypeCardWeight(c);
      // 内置数据保守标注：权重只允许整数 1–3（加载器上限 10 留给用户覆盖实验）
      assert.ok(Number.isInteger(w) && w >= 1 && w <= 3, `${a.id}: 权重越界 ${JSON.stringify(c)}`);
    }
    assert.ok(
      Number.isInteger(a.minMatches) && a.minMatches >= 1 && a.minMatches <= a.coreCards.length,
      `${a.id}: minMatches 取值非法`,
    );
    if (a.excludeCards !== undefined) {
      assert.ok(
        Array.isArray(a.excludeCards) && a.excludeCards.length >= 1,
        `${a.id}: excludeCards 空数组无意义`,
      );
      const own = new Set(a.coreCards.map((c) => normalizeCardId(archetypeCardId(c))));
      for (const ex of a.excludeCards) {
        assert.ok(idOk(ex), `${a.id}: excludeCards id 非法 ${ex}`);
        assert.ok(
          !own.has(normalizeCardId(ex)),
          `${a.id}: excludeCards 不得与自身核心卡相交（${ex}）`,
        );
      }
    }
  }
});

test('内置 archetypes.json：已是 2026 环境数据，不再包含经典系列卡', () => {
  for (const a of readBuiltinArchetypes()) {
    for (const c of [...a.coreCards.map(archetypeCardId), ...(a.excludeCards ?? [])]) {
      assert.ok(
        !/^(?:CORE_)?(?:EX1|CS1|CS2|NEW1)_/.test(c),
        `${a.id}: 仍引用经典卡 ${c}（对 2026 天梯恒不命中）`,
      );
    }
  }
});

test('内置 archetypes.json：每个原型用自身核心卡即可被 match 命中且过置信门槛', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  for (const a of readBuiltinArchetypes()) {
    const played = a.coreCards.map(archetypeCardId);
    const hit = db.match(a.klass, played, 'zh');
    assert.ok(hit, `${a.id}: 打出全部核心卡应命中`);
    assert.equal(hit!.name, a.name.zh, `${a.id}: 应命中自身而非同职业其他原型`);
    assert.equal(hit!.matchedCount, a.coreCards.length);
    assert.ok(hit!.confidence >= ARCHETYPE_CONFIDENCE_GATE, `${a.id}: 全核心命中应过门槛`);
    assert.equal(hit!.ambiguous, false, `${a.id}: 全核心命中不应歧义（同职业核心卡互不相交）`);
    // 英文名同样可取
    assert.equal(db.match(a.klass, played, 'en')!.name, a.name.en);
  }
});

test('内置 archetypes.json：任务原型单卡权重≥3 可单卡判定，其余原型单卡不误标', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  for (const a of readBuiltinArchetypes()) {
    const firstId = archetypeCardId(a.coreCards[0]);
    if (a.minMatches === 1) {
      // 单卡原型（任务猎/任务法/任务牧）：该卡必须是高权重独占签名
      assert.equal(a.coreCards.length, 1, `${a.id}: minMatches:1 原型应只有唯一信号卡`);
      assert.ok(
        archetypeCardWeight(a.coreCards[0]) >= SINGLE_HIT_MIN_WEIGHT,
        `${a.id}: 单卡原型的信号卡权重须 ≥ ${SINGLE_HIT_MIN_WEIGHT}`,
      );
      const hit = db.match(a.klass, [firstId], 'zh');
      assert.equal(hit?.name, a.name.zh, `${a.id}: 任务卡单卡应立即判定`);
      assert.ok(hit!.confidence >= ARCHETYPE_CONFIDENCE_GATE);
    } else {
      // P1-10 的核心诉求回归锁：常规原型打出 1 张核心卡不得出结论
      assert.equal(db.match(a.klass, [firstId], 'zh'), null, `${a.id}: 单张核心卡不应触发原型判定`);
    }
  }
});

test('内置 archetypes.json：任务卡负信号压制同职业兄弟原型', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  const list = readBuiltinArchetypes();
  const face = list.find((a) => a.id.startsWith('hunter-companion'));
  const quest = list.find((a) => a.id.startsWith('hunter-quest'));
  assert.ok(face && quest, '应存在伙伴猎与任务猎原型');
  assert.deepEqual(face!.excludeCards, [archetypeCardId(quest!.coreCards[0])]);
  // 伙伴猎全核心 + 任务卡：负信号把伙伴猎压到门槛之下，任务猎无歧义胜出
  const played = [...face!.coreCards.map(archetypeCardId), archetypeCardId(quest!.coreCards[0])];
  const hit = db.match('HUNTER', played, 'zh');
  assert.ok(hit);
  assert.equal(hit!.name, quest!.name.zh);
  assert.equal(hit!.ambiguous, false);
});

test('内置 archetypes.json：CORE_ 前缀归一化对真实数据生效', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  const face = readBuiltinArchetypes().find((a) => a.id.startsWith('hunter-companion'));
  assert.ok(face, '应存在伙伴猎原型（核心含 CORE_ 前缀卡）');
  // 打出的 id 统一翻转 CORE_ 前缀（有则去、无则加），仍应命中同一原型
  const flipped = face!.coreCards
    .map(archetypeCardId)
    .map((c) => (c.startsWith('CORE_') ? c.slice('CORE_'.length) : `CORE_${c}`));
  const hit = db.match(face!.klass, flipped, 'en');
  assert.ok(hit);
  assert.equal(hit!.name, face!.name.en);
});

test('内置 archetypes.json：同职业各原型 coreCards 互不相交（归一化后）', () => {
  const byClass = new Map<string, Archetype[]>();
  for (const a of readBuiltinArchetypes()) {
    const list = byClass.get(a.klass) ?? [];
    list.push(a);
    byClass.set(a.klass, list);
  }
  for (const [klass, list] of byClass) {
    const seen = new Map<string, string>();
    for (const a of list) {
      for (const c of a.coreCards) {
        const key = normalizeCardId(archetypeCardId(c));
        const owner = seen.get(key);
        assert.ok(
          !owner,
          `${klass}: 核心卡 ${archetypeCardId(c)} 同时属于 ${owner} 与 ${a.id}，会导致归属歧义`,
        );
        seen.set(key, a.id);
      }
    }
  }
});

test('负信号只降 score，coverage / matchedCount 用原始命中（D-18）', () => {
  const arch: Archetype[] = [
    {
      id: 'p',
      klass: 'PRIEST',
      name: { zh: '牧师', en: 'Priest' },
      coreCards: [
        { id: 'P_1', weight: 3 },
        { id: 'P_2', weight: 3 },
      ],
      minMatches: 2,
      excludeCards: ['X_9'],
    },
  ];
  const db = new ArchetypeDb();
  db.loadFromArray(arch);
  const clean = db.match('PRIEST', ['P_1', 'P_2', 'A', 'B'], 'zh');
  const penalized = db.match('PRIEST', ['P_1', 'P_2', 'X_9', 'B'], 'zh');
  assert.ok(clean && penalized);
  assert.equal(clean.matchedCount, 2);
  assert.equal(penalized.matchedCount, 2, 'matchedCount 是 UI 显示的真实命中数，不吃惩罚');
  assert.equal(penalized.score, clean.score * 0.25);
  // coverage = rawScore/totalWeight = 1（两张全中）：惩罚只经 evidence 一次，不再二次相乘
  const sample = Math.min(1, 4 / 4);
  const expected = Math.min(1, penalized.score / 4) * (0.6 + 0.4 * 1) * (0.8 + 0.2 * sample);
  assert.equal(penalized.confidence, Math.round(expected * 1000) / 1000);
});

test('match: 核心卡在加载期预归一，CORE_ 写法与打出 id 仍能对上（D-19）', () => {
  const db = new ArchetypeDb();
  db.loadFromArray([
    {
      id: 'dh',
      klass: 'DEMONHUNTER',
      name: { zh: '恶魔猎手', en: 'DH' },
      coreCards: ['CORE_D_1', { id: 'VAN_D_2', weight: 2 }],
      minMatches: 2,
    },
  ]);
  const hit = db.match('DEMONHUNTER', ['D_1', 'D_2'], 'zh');
  assert.equal(hit?.name, '恶魔猎手');
  assert.equal(hit?.matchedCount, 2);
  // core 列表回显的是原始写法，seen 用归一化后的键判断
  assert.deepEqual(
    hit?.core?.map((c) => [c.cardId, c.seen]),
    [
      ['CORE_D_1', true],
      ['VAN_D_2', true],
    ],
  );
  // 重新加载后编译结果同步更新（不能留着上一份预归一）
  db.loadFromArray([]);
  assert.equal(db.match('DEMONHUNTER', ['D_1', 'D_2'], 'zh'), null);
});

test('lookupArchetypeStat: 用 Object.hasOwn，0 / 空串不穿透且原型链键不命中（D-30）', () => {
  assert.equal(lookupArchetypeStat('a', { a: 0 }), 0, '真值判断会把 0 当未命中');
  assert.equal(lookupArchetypeStat('a', { a: '' }), '');
  assert.equal(lookupArchetypeStat('A', { a: 0 }), 0, '小写回退同样不吃真值判断');
  assert.equal(lookupArchetypeStat('constructor', { a: 1 }), undefined);
  assert.equal(lookupArchetypeStat('toString', { a: 1 }), undefined);
  assert.equal(lookupArchetypeStat('a', null), undefined);
});

/* ---------- D12：原型库按补丁比对给过期提醒 ---------- */

test('D12 archetypePatchNumber / archetypesStale：只比主版本，信息不全不下结论', () => {
  assert.equal(archetypePatchNumber('36.2'), 3602);
  assert.equal(archetypePatchNumber('37'), 3700);
  assert.equal(archetypePatchNumber('36.4.2'), 3604);
  assert.equal(archetypePatchNumber(''), undefined);
  assert.equal(archetypePatchNumber('补丁 36.2'), undefined);
  assert.equal(archetypePatchNumber(undefined), undefined);

  // 小版本推进不算过期：只动数值平衡，不至于让整套原型失效
  assert.equal(archetypesStale('36.2', '36.5'), false);
  assert.equal(archetypesStale('36.2', '36.4.2'), false);
  assert.equal(archetypesStale('36.2', '36.2'), false);
  // 主版本翻篇才算过期
  assert.equal(archetypesStale('36.2', '37.0'), true);
  assert.equal(archetypesStale('36.2', '37'), true);
  // 上游补丁号更旧（本地超前）不算过期
  assert.equal(archetypesStale('37.0', '36.2'), false);
  // 任一侧缺信息一律不下结论，不拿猜测吓唬用户
  assert.equal(archetypesStale(undefined, '37.0'), false);
  assert.equal(archetypesStale('36.2', undefined), false);
  // 构建号不是版本号：喂进来解析不出，按信息不全处理，不得误报过期（真机曾因此常年报「待更新」）
  assert.equal(archetypePatchNumber('251952'), undefined);
  assert.equal(archetypesStale('36.2', '251952'), false);
});

test('D12 ArchetypeDb：读出文件里的 patch 并据此判过期；旧文件无 patch 不误报', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-patch-'));
  const tagged = path.join(dir, 'tagged.json');
  fs.writeFileSync(
    tagged,
    JSON.stringify({
      version: 3,
      patch: '36.2',
      archetypes: [
        {
          id: 'a',
          klass: 'MAGE',
          name: { zh: '甲', en: 'A' },
          coreCards: ['CS2_029'],
          minMatches: 1,
        },
      ],
    }),
  );
  const db = new ArchetypeDb();
  db.loadFromFiles([tagged]);
  assert.equal(db.patchTag(), '36.2');
  assert.equal(db.isStale('37.0'), true);
  assert.equal(db.isStale('36.5'), false);
  assert.equal(db.isStale(undefined), false);

  const untagged = path.join(dir, 'untagged.json');
  fs.writeFileSync(
    untagged,
    JSON.stringify({
      version: 3,
      archetypes: [
        {
          id: 'b',
          klass: 'MAGE',
          name: { zh: '乙', en: 'B' },
          coreCards: ['CS2_029'],
          minMatches: 1,
        },
      ],
    }),
  );
  const legacy = new ArchetypeDb();
  legacy.loadFromFiles([untagged]);
  assert.equal(legacy.patchTag(), undefined);
  assert.equal(legacy.isStale('37.0'), false, '未标注补丁的旧文件不得被判成过期');
});

test('D12 内置 data/archetypes.json 带机读补丁号，与散文注释一致', () => {
  const file = path.join(__dirname, '..', '..', '..', 'data', 'archetypes.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8')) as { patch?: string; _comment?: string };
  assert.equal(typeof raw.patch, 'string');
  assert.ok(archetypePatchNumber(raw.patch) !== undefined, 'patch 必须能解析成数字');
  assert.ok(raw._comment?.includes(String(raw.patch)), '机读补丁号须与 _comment 里的说法一致');
});
