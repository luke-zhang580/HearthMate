import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { Archetype, ArchetypeDb, normalizeCardId } from '../archetypes';

/** 匹配逻辑用的合成样例（卡 id 取自 2026 现行系列，含义不重要，只测逻辑） */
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
});

test('loadFromFiles reads temp archetypes.json', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-'));
  const file = path.join(dir, 'archetypes.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 2, archetypes: sample }),
    'utf8',
  );
  const db = new ArchetypeDb();
  db.loadFromFiles([path.join(dir, 'missing.json'), file]);
  const hit = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.name, '法师A');
  assert.equal(hit!.matchedCount, 2);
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

test('match prefers higher matchedCount then shorter coreCards', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  // 两张命中时：mage-a 与 mage-b 并列命中 2，取 coreCards 更短的 mage-a
  const tied = db.match('MAGE', ['MEND_501', 'MEND_504'], 'zh');
  assert.equal(tied?.name, '法师A');

  // 三张共有核心全命中：3 vs 3 并列，coreCards 更短的 mage-a 胜出
  const three = db.match('MAGE', ['MEND_501', 'MEND_504', 'MEND_502'], 'en');
  assert.equal(three?.name, 'Mage A');
  assert.equal(three?.matchedCount, 3);

  // mage-b 多命中两张 → 命中数更高胜出
  const more = db.match(
    'MAGE',
    ['MEND_501', 'MEND_504', 'MEND_502', 'TLC_460', 'MEND_505'],
    'zh',
  );
  assert.equal(more?.name, '法师B');
  assert.equal(more?.matchedCount, 5);
});

/* ---------- 内置 data/archetypes.json（2026 圣甲虫年环境）的真实数据校验 ---------- */

// dist/main/test → 仓库根目录/data/archetypes.json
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

test('内置 archetypes.json：结构合法、id 唯一、字段完整', () => {
  const list = readBuiltinArchetypes();
  assert.ok(list.length >= 12, `原型数应覆盖主流环境，实际 ${list.length}`);
  assert.equal(new Set(list.map((a) => a.id)).size, list.length, 'id 应唯一');
  for (const a of list) {
    assert.ok(KNOWN_CLASSES.has(a.klass), `${a.id}: 未知职业码 ${a.klass}`);
    assert.ok(a.name && a.name.zh && a.name.en, `${a.id}: name.zh/en 必填`);
    assert.ok(Array.isArray(a.coreCards) && a.coreCards.length >= 1, `${a.id}: coreCards 非空`);
    assert.ok(
      a.coreCards.every((c) => typeof c === 'string' && /^[A-Za-z0-9_]+$/.test(c)),
      `${a.id}: coreCards 应为合法卡 id`,
    );
    assert.ok(
      Number.isInteger(a.minMatches) && a.minMatches >= 1 && a.minMatches <= a.coreCards.length,
      `${a.id}: minMatches 取值非法`,
    );
  }
});

test('内置 archetypes.json：已是 2026 环境数据，不再包含经典系列卡', () => {
  for (const a of readBuiltinArchetypes()) {
    for (const c of a.coreCards) {
      assert.ok(
        !/^(?:CORE_)?(?:EX1|CS1|CS2|NEW1)_/.test(c),
        `${a.id}: 仍引用经典卡 ${c}（对 2026 天梯恒不命中）`,
      );
    }
  }
});

test('内置 archetypes.json：每个原型用自身核心卡即可被 match 命中', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  for (const a of readBuiltinArchetypes()) {
    const hit = db.match(a.klass, a.coreCards, 'zh');
    assert.ok(hit, `${a.id}: 打出全部核心卡应命中`);
    assert.equal(hit!.name, a.name.zh, `${a.id}: 应命中自身而非同职业其他原型`);
    assert.equal(hit!.matchedCount, a.coreCards.length);
    // 英文名同样可取
    assert.equal(db.match(a.klass, a.coreCards, 'en')!.name, a.name.en);
  }
});

test('内置 archetypes.json：CORE_ 前缀归一化对真实数据生效', () => {
  const db = new ArchetypeDb();
  db.loadFromFiles([DATA_FILE]);
  const face = readBuiltinArchetypes().find((a) => a.id.startsWith('hunter-face'));
  assert.ok(face, '应存在打脸猎原型');
  // 打出的 id 统一翻转 CORE_ 前缀（有则去、无则加），仍应命中同一原型
  const flipped = face!.coreCards.map((c) =>
    c.startsWith('CORE_') ? c.slice('CORE_'.length) : `CORE_${c}`,
  );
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
        const key = normalizeCardId(c);
        const owner = seen.get(key);
        assert.ok(
          !owner,
          `${klass}: 核心卡 ${c} 同时属于 ${owner} 与 ${a.id}，会导致归属歧义`,
        );
        seen.set(key, a.id);
      }
    }
  }
});
