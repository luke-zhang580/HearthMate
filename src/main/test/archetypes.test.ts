import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { Archetype, ArchetypeDb, normalizeCardId } from '../archetypes';

const sample: Archetype[] = [
  {
    id: 'mage-a',
    klass: 'MAGE',
    name: { zh: '法师A', en: 'Mage A' },
    coreCards: ['CS2_029', 'EX1_294', 'CS2_024'],
    minMatches: 2,
  },
  {
    id: 'mage-b',
    klass: 'MAGE',
    name: { zh: '法师B', en: 'Mage B' },
    coreCards: ['CS2_029', 'EX1_294', 'CS2_024', 'EX1_279', 'CS2_032'],
    minMatches: 2,
  },
  {
    id: 'hunter-a',
    klass: 'HUNTER',
    name: { zh: '猎人A', en: 'Hunter A' },
    coreCards: ['EX1_539', 'EX1_536'],
    minMatches: 2,
  },
];

test('normalizeCardId strips CORE_ prefix', () => {
  assert.equal(normalizeCardId('CORE_CS2_029'), 'CS2_029');
  assert.equal(normalizeCardId('CS2_029'), 'CS2_029');
});

test('loadFromFiles reads temp archetypes.json', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-'));
  const file = path.join(dir, 'archetypes.json');
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, archetypes: sample }),
    'utf8',
  );
  const db = new ArchetypeDb();
  db.loadFromFiles([path.join(dir, 'missing.json'), file]);
  const hit = db.match('MAGE', ['CS2_029', 'EX1_294'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.name, '法师A');
  assert.equal(hit!.matchedCount, 2);
});

test('loadFromFiles skips missing and corrupt files', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-arch-'));
  const bad = path.join(dir, 'bad.json');
  const good = path.join(dir, 'good.json');
  fs.writeFileSync(bad, '{not json', 'utf8');
  fs.writeFileSync(good, JSON.stringify({ version: 1, archetypes: sample }), 'utf8');
  const db = new ArchetypeDb();
  db.loadFromFiles([path.join(dir, 'nope.json'), bad, good]);
  assert.ok(db.match('HUNTER', ['EX1_539', 'EX1_536'], 'en'));
});

test('match filters by klass', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  assert.equal(db.match('WARRIOR', ['CS2_029', 'EX1_294'], 'en'), null);
  assert.ok(db.match('MAGE', ['CS2_029', 'EX1_294'], 'en'));
});

test('match respects minMatches threshold', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  assert.equal(db.match('MAGE', ['CS2_029'], 'zh'), null);
  const hit = db.match('MAGE', ['CS2_029', 'EX1_294'], 'zh');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 2);
});

test('match normalizes CORE_ played ids', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  const hit = db.match('MAGE', ['CORE_CS2_029', 'CORE_EX1_294'], 'en');
  assert.ok(hit);
  assert.equal(hit!.matchedCount, 2);
  assert.equal(hit!.name, 'Mage A');
});

test('match prefers higher matchedCount then shorter coreCards', () => {
  const db = new ArchetypeDb();
  db.loadFromArray(sample);
  // 两张命中时：mage-a 与 mage-b 并列命中 2，取 coreCards 更短的 mage-a
  const tied = db.match('MAGE', ['CS2_029', 'EX1_294'], 'zh');
  assert.equal(tied?.name, '法师A');

  // 三张都命中且 mage-b 也有更多核心：仍并列 3 vs 3？mage-a 只有 3 张核心全中=3，mage-b=3
  // mage-a core 更短 → 仍选 mage-a
  const three = db.match('MAGE', ['CS2_029', 'EX1_294', 'CS2_024'], 'en');
  assert.equal(three?.name, 'Mage A');
  assert.equal(three?.matchedCount, 3);

  // mage-b 多命中两张 → 命中数更高胜出
  const more = db.match(
    'MAGE',
    ['CS2_029', 'EX1_294', 'CS2_024', 'EX1_279', 'CS2_032'],
    'zh',
  );
  assert.equal(more?.name, '法师B');
  assert.equal(more?.matchedCount, 5);
});
