import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { MetaStatsDb } from '../metaStats';

function writeMeta(dir: string, name: string, cards: Record<string, unknown>): string {
  const file = path.join(dir, name);
  fs.writeFileSync(
    file,
    JSON.stringify({ version: 1, updatedAt: '', cards }),
    'utf8',
  );
  return file;
}

test('loadFromFiles: 用户目录优先于内置', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const user = writeMeta(dir, 'user-meta.json', {
    CS2_029: { wr: 60, mullKeep: 70, mullWr: 58 },
  });
  const builtin = writeMeta(dir, 'builtin-meta.json', {
    CS2_029: { wr: 40, mullKeep: 30, mullWr: 35 },
    EX1_294: { wr: 50 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([user, builtin]);
  assert.equal(db.get('CS2_029')?.wr, 60);
  assert.equal(db.get('EX1_294'), undefined);
  assert.equal(db.isEmpty(), false);
});

test('get: CORE_ 前缀归一化匹配', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 52.3, mullKeep: 61, mullWr: 55.1 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  assert.equal(db.get('CORE_CS2_029')?.wr, 52.3);
  assert.equal(db.get('CS2_029')?.mullKeep, 61);

  const dir2 = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file2 = writeMeta(dir2, 'meta-core.json', {
    CORE_EX1_294: { wr: 48, mullKeep: 44 },
  });
  const db2 = new MetaStatsDb();
  db2.loadFromFiles([file2]);
  assert.equal(db2.get('EX1_294')?.wr, 48);
  assert.equal(db2.get('CORE_EX1_294')?.mullKeep, 44);
});

test('isEmpty: 空 cards / 未加载', () => {
  const db = new MetaStatsDb();
  assert.equal(db.isEmpty(), true);

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const empty = writeMeta(dir, 'empty.json', {});
  db.loadFromFiles([empty]);
  assert.equal(db.isEmpty(), true);
  assert.deepEqual(db.toMap(), {});
});

test('loadFromFiles: 坏 JSON / 缺失文件容错后读到有效文件', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const bad = path.join(dir, 'bad.json');
  fs.writeFileSync(bad, '{not json', 'utf8');
  const good = writeMeta(dir, 'good.json', {
    NEW1_012: { wr: 51, mullKeep: 56, mullWr: 53 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([path.join(dir, 'nope.json'), bad, good]);
  assert.equal(db.get('NEW1_012')?.wr, 51);
  assert.equal(db.isEmpty(), false);
});

test('mergeExternal: 合入外部字段并保留本地独有', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-meta-'));
  const file = writeMeta(dir, 'meta.json', {
    CS2_029: { wr: 50, mullKeep: 60 },
    LOCAL_ONLY: { wr: 40 },
  });
  const db = new MetaStatsDb();
  db.loadFromFiles([file]);
  db.mergeExternal({
    CS2_029: { wr: 55, mullWr: 52 },
    CLOUD_NEW: { wr: 48, mullKeep: 44, mullWr: 46 },
  });
  assert.equal(db.get('CS2_029')?.wr, 55);
  assert.equal(db.get('CS2_029')?.mullKeep, 60);
  assert.equal(db.get('CS2_029')?.mullWr, 52);
  assert.equal(db.get('LOCAL_ONLY')?.wr, 40);
  assert.equal(db.get('CLOUD_NEW')?.mullKeep, 44);
  assert.equal(db.get('CORE_CS2_029')?.wr, 55);
});
