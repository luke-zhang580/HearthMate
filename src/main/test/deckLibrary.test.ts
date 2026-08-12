import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { DeckLibrary } from '../deckLibrary';

function tmpFile(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-decklib-'));
  return path.join(dir, 'decks.json');
}

test('save / list / update / remove and reload from disk', () => {
  const file = tmpFile();
  const lib = new DeckLibrary(file);

  assert.equal(lib.list().length, 0);

  const saved = lib.save({
    name: 'Test Deck',
    code: 'AAEBTEST',
    klass: 'MAGE',
    tags: ['ladder'],
    notes: 'memo',
  });
  assert.ok(saved.id);
  assert.equal(saved.name, 'Test Deck');
  assert.equal(saved.code, 'AAEBTEST');
  assert.equal(saved.klass, 'MAGE');
  assert.deepEqual(saved.tags, ['ladder']);
  assert.equal(saved.notes, 'memo');
  assert.equal(lib.list().length, 1);

  const updated = lib.update(saved.id, { name: 'Renamed', tags: ['ladder', 'aggro'], notes: 'updated' });
  assert.ok(updated);
  assert.equal(updated!.name, 'Renamed');
  assert.deepEqual(updated!.tags, ['ladder', 'aggro']);
  assert.equal(updated!.notes, 'updated');
  assert.ok(updated!.updatedAt >= saved.updatedAt);

  // 落盘后新建实例应读回
  assert.ok(fs.existsSync(file));
  const reloaded = new DeckLibrary(file);
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].name, 'Renamed');
  assert.equal(reloaded.list()[0].id, saved.id);

  assert.equal(lib.remove(saved.id), true);
  assert.equal(lib.list().length, 0);
  assert.equal(lib.remove('missing'), false);

  const afterRemove = new DeckLibrary(file);
  assert.equal(afterRemove.list().length, 0);
});
