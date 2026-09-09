import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  DeckLibrary,
  DECK_LIBRARY_LOAD_FAILED,
  MAX_SAVED_DECKS,
  deckHeroClassFromDbf,
  deckLibDisplayName,
} from '../deckLibrary';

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

  const updated = lib.update(saved.id, {
    name: 'Renamed',
    tags: ['ladder', 'aggro'],
    notes: 'updated',
  });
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

test('损坏文件（根不是数组）回退空库、备份坏文件，之后可正常保存', () => {
  const file = tmpFile();
  fs.writeFileSync(file, '{"oops":1}', 'utf8');
  const lib = new DeckLibrary(file);
  assert.deepEqual(lib.list(), []);
  // 坏文件被备份为 <file>.corrupt-<ts>
  assert.ok(fs.readdirSync(path.dirname(file)).some((n) => n.includes('.corrupt-')));

  lib.save({ name: 'A', code: 'AAEBTEST' });
  const reloaded = new DeckLibrary(file);
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].name, 'A');
});

test('写盘失败时 update/remove 不污染内存状态', () => {
  const file = tmpFile();
  const lib = new DeckLibrary(file);
  const saved = lib.save({ name: 'Original', code: 'AAEBTEST' });
  const mutableFs = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((from: fs.PathLike, to: fs.PathLike) => {
    if (String(to) === file) {
      const err = new Error('denied') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return originalRename(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.throws(() => lib.update(saved.id, { name: 'Not persisted' }));
    assert.equal(lib.list()[0].name, 'Original');
    assert.throws(() => lib.remove(saved.id));
    assert.equal(lib.list().length, 1);
  } finally {
    mutableFs.renameSync = originalRename;
  }
  assert.equal(new DeckLibrary(file).list()[0].name, 'Original');
});

test('超上限旧库完整保留；删除一条不会顺带丢弃隐藏记录', () => {
  const file = tmpFile();
  const decks = Array.from({ length: MAX_SAVED_DECKS + 1 }, (_, i) => ({
    id: `id-${i}`,
    name: `Deck ${i}`,
    code: `CODE-${i}`,
    tags: [],
    notes: '',
    createdAt: i,
    updatedAt: i,
  }));
  fs.writeFileSync(file, JSON.stringify(decks), 'utf8');
  const lib = new DeckLibrary(file);
  assert.equal(lib.list().length, MAX_SAVED_DECKS + 1);
  assert.throws(() => lib.save({ name: 'blocked', code: 'NEW' }), /limit/);
  assert.equal(lib.remove(`id-${MAX_SAVED_DECKS}`), true);
  const reloaded = new DeckLibrary(file);
  assert.equal(reloaded.list().length, MAX_SAVED_DECKS);
  assert.ok(reloaded.list().some((deck) => deck.id === 'id-0'));
});

test('deckLibDisplayName：空白回退 fallback', () => {
  assert.equal(deckLibDisplayName('  Midrange  ', 'now'), 'Midrange');
  assert.equal(deckLibDisplayName('   ', 'now'), 'now');
  assert.equal(deckLibDisplayName(undefined, 'now'), 'now');
});

test('deckHeroClassFromDbf：缺 dbf 或库未命中则无职业', () => {
  const lookup = (dbf: number) => (dbf === 637 ? { cardClass: 'MAGE' } : undefined);
  assert.equal(deckHeroClassFromDbf(637, lookup), 'MAGE');
  assert.equal(deckHeroClassFromDbf(1, lookup), undefined);
  assert.equal(deckHeroClassFromDbf(undefined, lookup), undefined);
});

test('DeckLibrary: 瞬时读失败后 save/update/remove 抛错且不覆盖原文件', () => {
  const file = tmpFile();
  const original = JSON.stringify([
    {
      id: 'keep-me',
      name: 'Real Deck',
      code: 'AAEBKEEP',
      tags: [],
      notes: '',
      createdAt: 1,
      updatedAt: 1,
    },
  ]);
  fs.writeFileSync(file, original, 'utf8');
  const mutableFs = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathLike, ...args: unknown[]) => {
    if (String(target) === file) {
      const err = new Error('denied') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return (originalRead as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let lib: DeckLibrary;
  try {
    lib = new DeckLibrary(file);
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  assert.deepEqual(lib.list(), []);
  assert.throws(
    () => lib.save({ name: 'ghost', code: 'AAEBNEW' }),
    (err: unknown) => {
      assert.ok(err instanceof Error);
      assert.equal(err.message.startsWith(DECK_LIBRARY_LOAD_FAILED), true);
      return true;
    },
  );
  assert.throws(
    () => lib.update('keep-me', { name: 'nope' }),
    new RegExp(DECK_LIBRARY_LOAD_FAILED),
  );
  assert.throws(() => lib.remove('keep-me'), new RegExp(DECK_LIBRARY_LOAD_FAILED));
  assert.equal(fs.readFileSync(file, 'utf8'), original);
});

test('DeckLibrary.list: 返回快照拷贝，调用方改动不污染内部状态（D-22）', () => {
  const file = tmpFile();
  const lib = new DeckLibrary(file);
  lib.save({ name: 'A', code: 'AAEB' });
  const listed = lib.list();
  listed.length = 0;
  listed.push({ ...lib.list()[0], id: 'x', name: 'fake' });
  assert.equal(lib.list().length, 1);
  assert.equal(lib.list()[0].name, 'A');
  assert.notEqual(lib.list(), listed);
});

test('DeckLibrary: id 用 48 位随机而非 Math.random 6 位（D-34）', () => {
  const file = tmpFile();
  const lib = new DeckLibrary(file);
  const ids = new Set<string>();
  for (let i = 0; i < 200; i++) ids.add(lib.save({ name: `D${i}`, code: `AAE${i}` }).id);
  assert.equal(ids.size, 200);
  for (const id of ids) assert.match(id, /^[0-9a-z]+[0-9a-f]{12}$/);
});
