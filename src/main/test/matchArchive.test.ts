import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  appendMatchArchive,
  archiveIndexFrom,
  decodeArchiveIndex,
  matchArchiveIndexPath,
  matchArchivePath,
  matchesToCsv,
  MatchStore,
} from '../stats';
import type { MatchRecord } from '../types';

function tmp(prefix: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rec(ts: number, result: string, extra: Partial<MatchRecord> = {}): MatchRecord {
  return {
    ts,
    result,
    turns: 10,
    durationSec: 300,
    myClass: 'MAGE',
    oppClass: 'ROGUE',
    gameType: 'GT_RANKED',
    sourceKey: `k-${ts}`,
    ...extra,
  };
}

const MONTH_A = Date.UTC(2026, 0, 15, 12); // 2026-01
const MONTH_B = Date.UTC(2026, 5, 15, 12); // 2026-06
const DAY = 86_400_000;

/** 建一个「归档里 4 局、活动集里 3 局」的存储 */
function seed(): { store: MatchStore; file: string; archive: string } {
  const dir = tmp('hm-archive-');
  const file = path.join(dir, 'matches.json');
  const archive = matchArchivePath(file);
  appendMatchArchive(archive, [
    rec(MONTH_A, 'WON'),
    rec(MONTH_A + DAY, 'LOST'),
    rec(MONTH_A + 2 * DAY, 'WON', { myClass: 'DRUID' }),
    rec(MONTH_B, 'TIED'),
  ]);
  const store = new MatchStore(file);
  store.append(rec(MONTH_B + DAY, 'WON'));
  store.append(rec(MONTH_B + 2 * DAY, 'LOST'));
  store.append(rec(MONTH_B + 3 * DAY, 'WON'));
  return { store, file, archive };
}

test('D4 归档索引：按月聚合写盘，size 未变时不重读整份 JSONL', () => {
  const { store, archive } = seed();
  const index = store.archiveIndex();
  assert.equal(index.total, 4);
  assert.deepEqual(index.months['2026-01'], { w: 2, l: 1, tied: 0, total: 3 });
  assert.deepEqual(index.months['2026-06'], { w: 0, l: 0, tied: 1, total: 1 });
  const onDisk = decodeArchiveIndex(fs.readFileSync(matchArchiveIndexPath(archive), 'utf8'));
  assert.deepEqual(onDisk, index);

  // 新进程读同一份索引：不需要再解析归档正文
  const reopened = new MatchStore(store.archivePath().replace(/\.archive\.jsonl$/, '.json'));
  assert.equal(reopened.archivedCount(), 4);

  // 归档追加后 size 变化 → 索引自动重建
  appendMatchArchive(archive, [rec(MONTH_B + 10 * DAY, 'WON')]);
  assert.equal(reopened.archiveIndex().total, 5);
});

test('D4 归档索引：版本/字段不符的索引文件被拒收并重建', () => {
  const { store, archive } = seed();
  store.archiveIndex();
  fs.writeFileSync(matchArchiveIndexPath(archive), JSON.stringify({ v: 99, size: 0, total: 999 }));
  const fresh = new MatchStore(archive.replace(/\.archive\.jsonl$/, '.json'));
  assert.equal(fresh.archivedCount(), 4, '坏索引不得把 999 当真');
  assert.equal(decodeArchiveIndex('{'), undefined);
  assert.equal(decodeArchiveIndex(JSON.stringify({ v: 1, size: 1, total: 1 })), undefined);
  assert.deepEqual(archiveIndexFrom([], 0), { v: 1, size: 0, total: 0, months: {} });
});

test('D4 分页：默认只翻活动集并报归档局数；含归档后能一路翻到最早一局', () => {
  const { store } = seed();
  const activeOnly = store.page(0, 10);
  assert.equal(activeOnly.total, 3);
  assert.equal(activeOnly.archived, 4, '不含归档时也要告诉前端后面还有 4 局可翻');

  const all = store.page(0, 10, undefined, undefined, { includeArchived: true });
  assert.equal(all.total, 7);
  assert.equal(all.archived, undefined);
  assert.deepEqual(
    all.records.map((r) => r.ts),
    [
      MONTH_A,
      MONTH_A + DAY,
      MONTH_A + 2 * DAY,
      MONTH_B,
      MONTH_B + DAY,
      MONTH_B + 2 * DAY,
      MONTH_B + 3 * DAY,
    ],
    '归档在前、活动集在后，整体仍按时间升序',
  );

  // 「加载更早」：offset = 已加载的 3 局，再取 2 条就翻进了归档
  const older = store.page(3, 2, undefined, undefined, { includeArchived: true });
  assert.deepEqual(
    older.records.map((r) => r.ts),
    [MONTH_A + 2 * DAY, MONTH_B],
  );

  // 游标翻页：以活动集最旧一局为游标，回到归档
  const cursor = store.page(0, 2, undefined, 'source:k-' + String(MONTH_B + DAY), {
    includeArchived: true,
  });
  assert.deepEqual(
    cursor.records.map((r) => r.ts),
    [MONTH_A + 2 * DAY, MONTH_B],
  );
});

test('D4 摘要：含归档时口径覆盖全历史，范围进缓存键不串味', () => {
  const { store } = seed();
  const active = store.summary();
  assert.equal(active.total, 3);
  assert.equal(active.scope, 'active');
  assert.deepEqual(active.facets.months, ['2026-06']);

  const all = store.summary(undefined, { includeArchived: true });
  assert.equal(all.total, 7);
  assert.equal(all.scope, 'all');
  assert.deepEqual(all.facets.months.sort(), ['2026-01', '2026-06']);
  assert.equal(all.byClass.DRUID?.total, 1, '归档里的职业必须进 byClass');
  assert.deepEqual(all.months['2026-01'], { w: 2, l: 1, tied: 0, total: 3 });
  assert.equal(all.firstTs, MONTH_A);

  // 再取一次活动集摘要：不得被「含归档」的缓存串味
  assert.equal(store.summary().total, 3);
  assert.equal(store.summary(undefined, { includeArchived: true }).total, 7);

  // 带筛选同样生效
  const filtered = store.summary({ month: '2026-01' }, { includeArchived: true });
  assert.equal(filtered.total, 3);
  assert.equal(store.summary({ month: '2026-01' }).total, 0);
});

test('D4 CSV：allRecords 可选含归档，行数与顺序都对得上', () => {
  const { store } = seed();
  assert.equal(store.allRecords().length, 3);
  const all = store.allRecords({ includeArchived: true });
  assert.equal(all.length, 7);
  const csv = matchesToCsv(all);
  assert.equal(csv.split('\n').filter((l) => l.trim()).length, 8, '表头 + 7 行');
  assert.ok(csv.includes('DRUID'), '只存在于归档里的那局必须导出来');

  // 返回的是副本：调用方排序不污染内部不变量
  all.sort((a, b) => b.ts - a.ts);
  assert.equal(store.page(0, 10).records[0]?.ts, MONTH_B + DAY);
});

test('D4 清除全部战绩：归档索引一并失效，不得继续报旧局数', () => {
  const { store, archive } = seed();
  assert.equal(store.archivedCount(), 4);
  store.clearAll();
  assert.equal(store.archivedCount(), 0);
  assert.equal(store.page(0, 10, undefined, undefined, { includeArchived: true }).total, 0);
  assert.equal(fs.existsSync(matchArchiveIndexPath(archive)), false);
});
