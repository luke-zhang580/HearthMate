/**
 * 本地存档安全（D-01 / D-02 / D-09 / D-26 / D-29 / L-27）：
 * 滚动归档、元素级损坏备份、损坏后拒写、checkpoint 哈希键序无关、clearAll 原子性、
 * `.tmp` 启动清理与 `.corrupt-*` 上限。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  MatchStore,
  MAX_RECORDS,
  MATCH_STORE_UNPROTECTED,
  appendMatchArchive,
  matchArchivePath,
  readMatchArchive,
  stableStringify,
} from '../stats';
import {
  CORRUPT_BACKUP_KEEP,
  STALE_TEMP_MAX_AGE_MS,
  cleanupStaleTempFiles,
  pruneCorruptBackups,
  readJsonArraySafe,
  type JsonCorruptInfo,
} from '../fsSafe';
import { DeckLibrary, DECK_LIBRARY_LOAD_FAILED, MAX_DECK_WAL_OPS } from '../deckLibrary';
import type { MatchRecord } from '../types';

function tmpDir(tag: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), `hm-${tag}-`));
}

function rec(ts: number): MatchRecord {
  return { ts, sourceKey: `m-${ts}`, result: ts % 2 ? 'WON' : 'LOST', turns: 1, durationSec: 1 };
}

function corruptFiles(dir: string, base: string): string[] {
  return fs.readdirSync(dir).filter((n) => n.startsWith(`${base}.corrupt-`));
}

/* ---------- D-01 滚动归档 ---------- */

test('MatchStore: 5200 次 append 后活动集 2000 条，被挤出的 3200 条按顺序进归档（D-01 / Q2）', () => {
  const dir = tmpDir('stats-roll');
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  for (let i = 1; i <= 5_200; i++) store.append(rec(i));

  assert.equal(MAX_RECORDS, 2_000, '用户裁决 Q2：上限 2000，语义为滚动');
  const active = store.list();
  assert.equal(active.length, 2_000);
  assert.equal(active[0].ts, 3_201);
  assert.equal(active.at(-1)?.ts, 5_200);

  const archived = readMatchArchive(store.archivePath());
  assert.equal(archived.length, 3_200, '被挤出的记录必须全部落到归档文件，不得静默丢弃');
  assert.deepEqual(
    archived.map((r) => r.ts),
    Array.from({ length: 3_200 }, (_, i) => i + 1),
    '归档顺序即被挤出的先后顺序',
  );
  assert.equal(store.archivePath(), matchArchivePath(file));
  assert.deepEqual(store.issues(), [], '一切正常时不向状态页报问题');

  // 重启后活动集不变，也不会把同一批再归档一次
  const reopened = new MatchStore(file);
  assert.equal(reopened.list().length, 2_000);
  assert.equal(reopened.list()[0].ts, 3_201);
  assert.equal(readMatchArchive(store.archivePath()).length, 3_200);
});

test('MatchStore: 归档写失败时不裁剪、不覆盖，且向状态页透出（D-01）', () => {
  const dir = tmpDir('stats-archive-fail');
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  for (let i = 1; i <= MAX_RECORDS; i++) store.append(rec(i));
  const snapshotBefore = fs.readFileSync(file, 'utf8');

  // 归档路径占位成目录：openSync(file,'a') 必失败
  fs.mkdirSync(matchArchivePath(file));
  store.append(rec(MAX_RECORDS + 1));

  assert.equal(store.list().length, MAX_RECORDS + 1, '归档失败则本轮不裁剪');
  assert.equal(store.list()[0].ts, 1, '最旧记录仍在活动集里，没有被丢弃');
  const issue = store.issues().find((i) => i.kind === 'archive-failed');
  assert.ok(issue, '归档失败必须透出到 AppState');
  assert.equal(issue?.store, 'matches');

  fs.rmdirSync(matchArchivePath(file));
  store.append(rec(MAX_RECORDS + 2));
  assert.equal(store.list().length, MAX_RECORDS, '归档恢复后补做裁剪');
  assert.deepEqual(
    readMatchArchive(matchArchivePath(file)).map((r) => r.ts),
    [1, 2],
  );
  assert.equal(
    store.issues().some((i) => i.kind === 'archive-failed'),
    false,
    '成功后清除问题',
  );
  assert.ok(snapshotBefore.length > 0);
});

test('MatchStore: 升级路径——旧版 5000 条快照在 compact 覆盖前先归档 3000 条（D-01）', () => {
  const dir = tmpDir('stats-upgrade');
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, JSON.stringify(Array.from({ length: 5_000 }, (_, i) => rec(i + 1))));
  const store = new MatchStore(file);
  assert.equal(store.list().length, 2_000);
  assert.equal(store.list()[0].ts, 3_001);
  const archived = readMatchArchive(store.archivePath());
  assert.equal(archived.length, 3_000);
  assert.equal(archived[0].ts, 1);
  assert.equal(archived.at(-1)?.ts, 3_000);
  // 归档完成后磁盘快照已被压缩，重启不重复归档
  assert.equal((JSON.parse(fs.readFileSync(file, 'utf8')) as unknown[]).length, 2_000);
  assert.equal(readMatchArchive(new MatchStore(file).archivePath()).length, 3_000);
});

test('appendMatchArchive: 上次崩溃留下的半行不吞掉后续批次（D-01）', () => {
  const dir = tmpDir('archive-halfline');
  const file = path.join(dir, 'matches.archive.jsonl');
  appendMatchArchive(file, [rec(1)]);
  fs.appendFileSync(file, '{"ts":2,"resu'); // 崩溃留下的半行
  appendMatchArchive(file, [rec(3)]);
  assert.deepEqual(
    readMatchArchive(file).map((r) => r.ts),
    [1, 3],
  );
  appendMatchArchive(file, []);
  assert.equal(readMatchArchive(file).length, 2, '空批次不写入');
});

/* ---------- D-02 元素级损坏 ---------- */

test('readJsonArraySafe: 元素级损坏先备份再重写，回调带 dropped/total（D-02）', () => {
  const dir = tmpDir('elem-corrupt');
  const file = path.join(dir, 'items.json');
  fs.writeFileSync(file, JSON.stringify([{ id: 1 }, null, { id: 2 }, 'x']));
  const seen: JsonCorruptInfo[] = [];
  const kept = readJsonArraySafe<{ id: number }>(file, [], undefined, {
    element: (item) =>
      item && typeof item === 'object' && typeof (item as { id?: unknown }).id === 'number'
        ? (item as { id: number })
        : null,
    rewrite: true,
    indent: 1,
    onCorrupt: (info) => seen.push(info),
  });
  assert.deepEqual(kept, [{ id: 1 }, { id: 2 }]);
  assert.equal(seen.length, 1);
  assert.equal(seen[0].kind, 'elements');
  assert.equal(seen[0].dropped, 2);
  assert.equal(seen[0].total, 4);
  assert.equal(seen[0].rewritten, true);
  assert.ok(seen[0].backup, '丢弃前必须留 .corrupt-<ts> 备份');
  assert.deepEqual(JSON.parse(fs.readFileSync(seen[0].backup!, 'utf8')), [
    { id: 1 },
    null,
    { id: 2 },
    'x',
  ]);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), [{ id: 1 }, { id: 2 }]);
});

test('MatchStore: 部分条目非法时备份 + 重写 + 透出，且 compact 不再永久覆盖旧记录（D-02）', () => {
  const dir = tmpDir('stats-elem');
  const file = path.join(dir, 'matches.json');
  const raw: unknown[] = [];
  for (let i = 1; i <= 200; i++) raw.push(i % 2 ? rec(i) : { ts: i, turns: 1, durationSec: 1 });
  fs.writeFileSync(file, JSON.stringify(raw));

  const store = new MatchStore(file);
  assert.equal(store.list().length, 100, '缺 result 的 100 条被清洗掉');
  const backups = corruptFiles(dir, 'matches.json');
  assert.equal(backups.length, 1, '必须留下 .corrupt 备份（此前全程无备份文件）');
  assert.equal((JSON.parse(fs.readFileSync(path.join(dir, backups[0]), 'utf8')) as []).length, 200);

  const issue = store.issues().find((i) => i.kind === 'corrupt');
  assert.ok(issue);
  assert.equal(issue?.store, 'matches');
  assert.equal(issue?.dropped, 100);
  assert.equal(issue?.total, 200);
  assert.equal(issue?.backup, backups[0]);

  // 备份 + 重写都成功 → 磁盘已是合法快照，可以继续正常写
  store.append(rec(1_001));
  assert.equal(new MatchStore(file).list().length, 101);
});

test('DeckLibrary: 元素级损坏同样备份 + 透出；备份失败则拒写（D-02 / D-09）', () => {
  const dir = tmpDir('decklib-elem');
  const file = path.join(dir, 'decks.json');
  fs.writeFileSync(
    file,
    JSON.stringify([{ id: 'a', name: 'A', code: 'AAEB', createdAt: 1 }, null, 42]),
  );
  const lib = new DeckLibrary(file);
  assert.equal(lib.list().length, 1);
  const issue = lib.issues().find((i) => i.kind === 'corrupt');
  assert.equal(issue?.store, 'decks');
  assert.equal(issue?.dropped, 2);
  assert.equal(corruptFiles(dir, 'decks.json').length, 1);
  lib.save({ name: 'B', code: 'AAEC' });
  assert.equal(new DeckLibrary(file).list().length, 2);

  // 备份复制失败 → 不重写、拒写
  const dir2 = tmpDir('decklib-elem-nobackup');
  const file2 = path.join(dir2, 'decks.json');
  const body = JSON.stringify([{ id: 'a', name: 'A', code: 'AAEB', createdAt: 1 }, null]);
  fs.writeFileSync(file2, body);
  const mutable = fsDefault as unknown as { copyFileSync: typeof fs.copyFileSync };
  const original = mutable.copyFileSync;
  mutable.copyFileSync = (() => {
    throw new Error('backup denied');
  }) as typeof fs.copyFileSync;
  let lib2: DeckLibrary;
  try {
    lib2 = new DeckLibrary(file2);
  } finally {
    mutable.copyFileSync = original;
  }
  assert.equal(fs.readFileSync(file2, 'utf8'), body, '备份失败绝不重写原文件');
  assert.throws(() => lib2.save({ name: 'C', code: 'AAED' }), /deck-library-load-failed/);
});

/* ---------- D-09 损坏后禁止 compact 覆盖 ---------- */

test('MatchStore: 根级损坏后本次启动不 compact 覆盖，.corrupt 保留可恢复（D-09）', () => {
  const dir = tmpDir('stats-root-corrupt');
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, '[{"ts":1,"result":"WON"'); // 半截 JSON
  const store = new MatchStore(file);
  const backups = corruptFiles(dir, 'matches.json');
  assert.equal(backups.length, 1);
  const issue = store.issues().find((i) => i.kind === 'corrupt');
  assert.ok(issue, '损坏必须透出而不是只留一个无人看的备份文件');
  assert.equal(issue?.backup, backups[0]);

  for (let i = 0; i < 200; i++) store.append(rec(i + 1)); // 越过 MAX_WAL_OPS
  assert.equal(fs.existsSync(file), false, 'snapshotLoadFailed 时禁止新建近空快照');
  assert.ok(fs.readFileSync(`${file}.wal`, 'utf8').length > 0, 'WAL 仍保留本次新增对局');

  // 恢复入口：把 .corrupt 改回原名后重启，WAL 在其上重放
  fs.writeFileSync(file, JSON.stringify([rec(9_000)]));
  const recovered = new MatchStore(file).list();
  assert.equal(recovered[0].ts, 9_000);
  assert.equal(recovered.length, 201);
});

test('MatchStore: 读盘 I/O 持续失败时拒绝 clearAll，也不覆盖磁盘（D-09 / D-29）', () => {
  const dir = tmpDir('stats-readfail');
  const file = path.join(dir, 'matches.json');
  const body = JSON.stringify([rec(1), rec(2)]);
  fs.writeFileSync(file, body);
  const mutable = fsDefault as unknown as { readFileSync: typeof fs.readFileSync };
  const original = mutable.readFileSync;
  mutable.readFileSync = ((f: fs.PathOrFileDescriptor, ...rest: unknown[]) => {
    if (String(f) === file) {
      const error = new Error('simulated EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (original as (...a: unknown[]) => string)(f, ...rest);
  }) as typeof fs.readFileSync;
  let store: MatchStore;
  try {
    store = new MatchStore(file);
  } finally {
    mutable.readFileSync = original;
  }
  assert.equal(store.list().length, 0);
  assert.equal(store.issues().find((i) => i.kind === 'read-error')?.store, 'matches');
  assert.throws(() => store.clearAll(), new RegExp(MATCH_STORE_UNPROTECTED));
  assert.equal(fs.readFileSync(file, 'utf8'), body, '内存是空的，绝不能拿它覆盖磁盘历史');
});

/* ---------- D-29 clearAll 原子性 ---------- */

test('MatchStore.clearAll: WAL 写失败时回滚快照且内存不变（D-29）', () => {
  const dir = tmpDir('stats-clearall');
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append(rec(1));
  store.append(rec(2));
  const wal = `${file}.wal`;

  const mutable = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const original = mutable.renameSync;
  mutable.renameSync = ((from: fs.PathLike, to: fs.PathLike) => {
    if (String(to) === wal) throw new Error('simulated WAL write failure');
    return original(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.throws(() => store.clearAll(), /simulated WAL write failure/);
  } finally {
    mutable.renameSync = original;
  }
  assert.equal(store.list().length, 2, '写盘失败内存不变');
  assert.deepEqual(
    (JSON.parse(fs.readFileSync(file, 'utf8')) as MatchRecord[]).map((r) => r.ts),
    [1, 2],
    '第一步写空的快照必须回滚，不能留下磁盘空 / 内存满',
  );
  assert.equal(store.clearAll(), 2);
  assert.equal(store.list().length, 0);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), []);
});

/* ---------- D-26 checkpoint 哈希键序无关 ---------- */

test('stableStringify: 键序漂移后 checkpoint 哈希仍相等（D-26）', () => {
  assert.equal(stableStringify({ a: 1, b: [2, 3] }), stableStringify({ b: [2, 3], a: 1 }));
  assert.equal(stableStringify({ a: undefined, b: 1 }), '{"b":1}');
  assert.equal(stableStringify([1, undefined, 'x']), '[1,null,"x"]');
  assert.equal(stableStringify(null), 'null');

  const dir = tmpDir('stats-hash');
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append(rec(1));
  const internal = store as unknown as { compact(): void; records: MatchRecord[] };
  internal.compact();
  assert.equal(store.setNote('source:m-1', 'note'), true); // 触发键序漂移
  internal.compact();
  const reopened = new MatchStore(file);
  assert.equal(reopened.list()[0].note, 'note');
});

/* ---------- D-10 summary 记忆化 ---------- */

test('MatchStore.summary: 同筛选记忆化，记录变更后失效（D-10）', () => {
  const dir = tmpDir('stats-summary-memo');
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  for (let i = 1; i <= 50; i++) store.append(rec(i));
  const first = store.summary();
  assert.equal(store.summary(), first, '记录未变时返回同一对象');
  assert.notEqual(store.summary({ result: 'WON' }), first, '不同筛选各自缓存');
  store.append(rec(51));
  const after = store.summary();
  assert.notEqual(after, first);
  assert.equal(after.total, 51);
  assert.equal(after.streak?.result, 'WON');
});

/* ---------- L-27 .tmp 清理 / .corrupt 上限 / 无 Atomics.wait ---------- */

test('cleanupStaleTempFiles: 只清超龄的、非本进程的、同目标的 .tmp（L-27）', () => {
  const dir = tmpDir('tmp-clean');
  const stale = path.join(dir, '.matches.json.4242.deadbeef.tmp');
  const fresh = path.join(dir, '.matches.json.4243.cafebabe.tmp');
  const mine = path.join(dir, `.matches.json.${process.pid}.0badf00d.tmp`);
  const other = path.join(dir, '.decks.json.4244.12345678.tmp');
  const normal = path.join(dir, 'matches.json');
  for (const f of [stale, fresh, mine, other, normal]) fs.writeFileSync(f, 'x');
  const old = Date.now() - STALE_TEMP_MAX_AGE_MS - 60_000;
  for (const f of [stale, other]) fs.utimesSync(f, new Date(old), new Date(old));

  const removed = cleanupStaleTempFiles(dir, { baseName: 'matches.json' });
  assert.deepEqual(removed, [path.basename(stale)]);
  assert.equal(fs.existsSync(stale), false);
  for (const f of [fresh, mine, other, normal]) assert.equal(fs.existsSync(f), true, f);
  assert.deepEqual(cleanupStaleTempFiles(path.join(dir, 'nope')), []);
});

test('pruneCorruptBackups: 同一目标最多留 5 份，删最旧（L-27）', () => {
  const dir = tmpDir('corrupt-cap');
  const file = path.join(dir, 'matches.json');
  for (let i = 1; i <= CORRUPT_BACKUP_KEEP + 3; i++) {
    fs.writeFileSync(`${file}.corrupt-${1_000 + i}`, 'x');
  }
  const removed = pruneCorruptBackups(file);
  assert.deepEqual(removed, [
    'matches.json.corrupt-1001',
    'matches.json.corrupt-1002',
    'matches.json.corrupt-1003',
  ]);
  assert.equal(corruptFiles(dir, 'matches.json').length, CORRUPT_BACKUP_KEEP);
});

test('fsSafe 源码锁：同步路径不再用 Atomics.wait 阻塞主线程（L-27）', () => {
  const src = fs.readFileSync(path.resolve(__dirname, '../../../src/main/fsSafe.ts'), 'utf8');
  assert.doesNotMatch(src, /Atomics\.wait\(/);
  assert.doesNotMatch(src, /SharedArrayBuffer/);
  assert.match(src, /new Promise\(\(resolve\) => setTimeout\(resolve, ms\)\)/);
});

/* ---------- P2-19 清除全部战绩必须一并处理归档 ---------- */

test('P2-19：clearAll 先把归档备份成 .archive.pre-clear-<ts>.jsonl，再清空归档', () => {
  const dir = tmpDir('clear-archive');
  const file = path.join(dir, 'matches.json');
  const archive = matchArchivePath(file);
  appendMatchArchive(archive, [
    { ...rec(1), oppName: 'Foo#1234' },
    { ...rec(3), oppName: 'Bar#9' },
  ]);
  fs.writeFileSync(file, JSON.stringify([rec(2)]));
  const store = new MatchStore(file);
  assert.equal(store.clearAll(), 1);
  assert.deepEqual(readMatchArchive(archive), [], '归档里的对手名必须一并清除');
  const backups = fs.readdirSync(dir).filter((name) => name.includes('.archive.pre-clear-'));
  assert.equal(backups.length, 1, '清除前必须留下归档备份');
  const saved = readMatchArchive(path.join(dir, backups[0]));
  assert.equal(saved.length, 2);
  assert.equal(saved[0].oppName, 'Foo#1234');
});

test('P2-19：归档备份失败即放弃清除（备份先行，M-01 口径）', () => {
  const dir = tmpDir('clear-archive-nobak');
  const file = path.join(dir, 'matches.json');
  const archive = matchArchivePath(file);
  appendMatchArchive(archive, [{ ...rec(1), oppName: 'Foo#1234' }]);
  fs.writeFileSync(file, JSON.stringify([rec(2)]));
  const store = new MatchStore(file);
  const mutableFs = fsDefault as unknown as { copyFileSync: typeof fs.copyFileSync };
  const originalCopy = mutableFs.copyFileSync;
  mutableFs.copyFileSync = (() => {
    throw new Error('backup denied');
  }) as typeof fs.copyFileSync;
  try {
    assert.throws(() => store.clearAll());
  } finally {
    mutableFs.copyFileSync = originalCopy;
  }
  assert.equal(store.list().length, 1, '放弃时内存不动');
  assert.equal(readMatchArchive(archive).length, 1, '放弃时归档不动');
  assert.equal(
    (JSON.parse(fs.readFileSync(file, 'utf8')) as unknown[]).length,
    1,
    '放弃时快照不动',
  );
});

test('N07：归档已清空后快照写入失败必须恢复归档', () => {
  const dir = tmpDir('clear-archive-snapfail');
  const file = path.join(dir, 'matches.json');
  const archive = matchArchivePath(file);
  appendMatchArchive(archive, [{ ...rec(1), oppName: 'Keep#1' }]);
  fs.writeFileSync(file, JSON.stringify([rec(2)]));
  const store = new MatchStore(file);
  const mutable = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const original = mutable.renameSync;
  mutable.renameSync = ((from: fs.PathLike, to: fs.PathLike) => {
    if (String(to) === file) throw new Error('snapshot fail after archive clear');
    return original(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.throws(() => store.clearAll(), /snapshot fail after archive clear/);
  } finally {
    mutable.renameSync = original;
  }
  assert.equal(store.list().length, 1, '失败时内存不动');
  assert.equal(readMatchArchive(archive).length, 1, '已清空的归档必须回滚');
  assert.equal(readMatchArchive(archive)[0]?.oppName, 'Keep#1');
});

test('N07：启动时发现 mutating journal 则恢复快照与归档', () => {
  const dir = tmpDir('clear-journal-recover');
  const file = path.join(dir, 'matches.json');
  const archive = matchArchivePath(file);
  fs.writeFileSync(file, '[]');
  fs.writeFileSync(archive, '');
  const snapBak = `${file}.clear-restore-1`;
  const archBak = `${archive}.clear-restore-1`;
  fs.writeFileSync(snapBak, JSON.stringify([rec(9)]));
  fs.writeFileSync(archBak, `${JSON.stringify({ ...rec(9), oppName: 'Keep#1' })}\n`);
  fs.writeFileSync(
    path.join(dir, 'matches.clear-journal.json'),
    JSON.stringify({
      v: 1,
      phase: 'mutating',
      snapshotBackup: snapBak,
      archiveBackup: archBak,
    }),
  );
  const store = new MatchStore(file);
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0]?.sourceKey, 'm-9');
  assert.equal(readMatchArchive(archive).length, 1);
  assert.equal(readMatchArchive(archive)[0]?.oppName, 'Keep#1');
  assert.equal(fs.existsSync(path.join(dir, 'matches.clear-journal.json')), false);
});

test('N02：deckStats 不受 summary 筛选影响，一胜一负恒 50%', () => {
  const dir = tmpDir('deck-stats-filter');
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const code = 'AAEBAZICApcD7AIOHLACkAOkA+0E7QXtBYgH2QqWqgKDrwKRsAL2vwKQ0QLY0QIA';
  store.append({
    ts: 1,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    deckCode: code,
    oppClass: 'WARRIOR',
  });
  store.append({
    ts: 2,
    result: 'LOST',
    turns: 1,
    durationSec: 1,
    deckCode: code,
    oppClass: 'PRIEST',
  });
  const filtered = store.summary({ result: 'WON' });
  assert.equal(filtered.w, 1);
  assert.equal(filtered.l, 0);
  const stats = store.deckStats(code);
  assert.equal(stats.scope, 'active');
  assert.equal(stats.activeLimit, MAX_RECORDS);
  assert.equal(stats.w, 1);
  assert.equal(stats.l, 1);
  assert.equal(stats.rate, 50);
  assert.equal(stats.total, 2);
});

test('U8：deckStats 按「同名 ∪ 同牌表」聚合，换一张牌统计不归零', () => {
  const dir = tmpDir('deck-stats-byname');
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const v1 = 'AAEBAZICApcD7AIOHLACkAOkA+0E7QXtBYgH2QqWqgKDrwKRsAL2vwKQ0QLY0QIA';
  // 同一套牌改了一张：牌表指纹不同，玩家心里仍是同一套
  const v2 = 'AAEBAZICApcD7AIOHLACkAOkA+0E7QXtBYgH2QqWqgKDrwKRsAL2vwKQ0QLZ0QIA';
  const rec = (ts: number, result: string, deckCode: string, deckName?: string) => ({
    ts,
    result,
    turns: 1,
    durationSec: 1,
    deckCode,
    oppClass: 'WARRIOR',
    ...(deckName ? { deckName } : {}),
  });
  store.append(rec(1, 'WON', v1, '快攻猎'));
  store.append(rec(2, 'LOST', v1, '快攻猎'));
  store.append(rec(3, 'WON', v2, '快攻猎'));
  // 同名但另一套牌不该混进来——这里用不同名字验证隔离
  store.append(rec(4, 'WON', v2, '奇迹贼'));

  // 不给名字 = 老行为：只认牌表指纹
  const onlyList = store.deckStats(v1);
  assert.equal(onlyList.total, 2);
  assert.equal(onlyList.byNameCount, 0);

  // 给了名字：v2 那局按名字聚进来
  const byName = store.deckStats(v1, '快攻猎');
  assert.equal(byName.total, 3);
  assert.equal(byName.w, 2);
  assert.equal(byName.l, 1);
  assert.equal(byName.byNameCount, 1, '多出来的那一局要能说明出处');
  assert.equal(byName.byOpp.WARRIOR?.total, 3);

  // 别的卡组名不受影响
  assert.equal(store.deckStats(v2, '奇迹贼').total, 2, 'v2 牌表 2 局 + 同名 0 局');

  // 空名字与未命名记录：不得把所有未命名对局聚成一坨
  store.append(rec(5, 'WON', v2));
  assert.equal(store.deckStats(v1, '').total, 2, '空名字退回纯牌表匹配');
  assert.equal(store.deckStats(v1, '   ').total, 2, '全空白同样退回纯牌表匹配');
});

test('N07：clearAll 成功后保留 pending-matches.pre-clear 并列入 lastClearBackups', () => {
  const dir = tmpDir('clear-pending-bak');
  const file = path.join(dir, 'matches.json');
  const pending = path.join(dir, 'pending-matches.json');
  const pendingBody = JSON.stringify({ v: 1, pending: [{ ts: 1 }], failed: [] });
  fs.writeFileSync(file, JSON.stringify([rec(2)]));
  fs.writeFileSync(pending, pendingBody);
  const store = new MatchStore(file, { pendingFile: pending });
  assert.equal(store.clearAll(), 1);
  const backups = fs
    .readdirSync(dir)
    .filter((name) => /^pending-matches\.pre-clear-\d+\.json$/.test(name));
  assert.equal(backups.length, 1, '成功路径须留下 pending 持久备份');
  assert.equal(fs.readFileSync(path.join(dir, backups[0]!), 'utf8'), pendingBody);
  assert.ok(
    store.lastClearBackups.some((p) => path.basename(p) === backups[0]),
    'lastClearBackups 须含 pending-matches.pre-clear-*',
  );
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.clear-restore-')),
    false,
    '事务副本成功后应删除',
  );
});

/* ---------- R01 WAL 读失败不得当成无增量 ---------- */

function occupyWalPath(wal: string): string {
  const hidden = `${wal}.hidden`;
  if (fs.existsSync(wal)) fs.renameSync(wal, hidden);
  fs.mkdirSync(wal);
  return hidden;
}

function restoreWalPath(wal: string, hidden: string): void {
  fs.rmSync(wal, { recursive: true, force: true });
  if (fs.existsSync(hidden)) fs.renameSync(hidden, wal);
}

test('R01 MatchStore：WAL 读失败有 issue、不 compact 清空原 WAL；ENOENT 仍可建新库', () => {
  const dir = tmpDir('stats-wal-eacces');
  const file = path.join(dir, 'matches.json');
  const wal = `${file}.wal`;
  const first = new MatchStore(file);
  first.append(rec(42));
  assert.ok(fs.existsSync(wal), '首条应在 WAL');
  const hidden = occupyWalPath(wal);
  const blocked = new MatchStore(file);
  restoreWalPath(wal, hidden);
  assert.equal(blocked.list().length, 0, '读失败时内存只有旧快照');
  const issue = blocked.issues().find((item) => item.kind === 'read-error');
  assert.ok(issue, 'WAL 读失败必须透出');
  assert.match(issue?.detail ?? '', /wal:/);
  assert.throws(() => blocked.clearAll(), new RegExp(MATCH_STORE_UNPROTECTED));
  for (let i = 0; i < 100; i++) blocked.append(rec(1_000 + i));
  const reopened = new MatchStore(file);
  assert.ok(
    reopened.list().some((r) => r.sourceKey === 'm-42'),
    '原 WAL 增量在压缩后仍在',
  );
  assert.ok(
    reopened.list().some((r) => r.sourceKey === 'm-1000'),
    '读失败后允许追加的新记录也保留',
  );

  const freshDir = tmpDir('stats-wal-enoent');
  const freshFile = path.join(freshDir, 'matches.json');
  const fresh = new MatchStore(freshFile);
  assert.deepEqual(fresh.issues(), []);
  fresh.append(rec(1));
  assert.equal(new MatchStore(freshFile).list()[0]?.sourceKey, 'm-1');
});

test('R01 DeckLibrary：WAL 读失败拒写且不 compact；ENOENT 可建新库', () => {
  const dir = tmpDir('decklib-wal-eacces');
  const file = path.join(dir, 'decks.json');
  const wal = `${file}.wal`;
  const lib = new DeckLibrary(file);
  const saved = lib.save({ name: 'Keep', code: 'AAEBKEEP' });
  const hidden = occupyWalPath(wal);
  const blocked = new DeckLibrary(file);
  restoreWalPath(wal, hidden);
  assert.deepEqual(blocked.list(), []);
  assert.ok(
    blocked.issues().some((item) => item.kind === 'read-error' && item.detail?.startsWith('wal:')),
  );
  assert.throws(
    () => blocked.save({ name: 'ghost', code: 'AAEBNEW' }),
    new RegExp(DECK_LIBRARY_LOAD_FAILED),
  );
  for (let i = 0; i < MAX_DECK_WAL_OPS; i++) {
    assert.throws(
      () => blocked.save({ name: `x${i}`, code: `C${i}` }),
      new RegExp(DECK_LIBRARY_LOAD_FAILED),
    );
  }
  const recovered = new DeckLibrary(file);
  assert.equal(
    recovered.list().some((d) => d.id === saved.id),
    true,
    '原 WAL 未被清空',
  );

  const freshDir = tmpDir('decklib-wal-enoent');
  const freshFile = path.join(freshDir, 'decks.json');
  const fresh = new DeckLibrary(freshFile);
  assert.deepEqual(fresh.issues(), []);
  fresh.save({ name: 'A', code: 'AAEB' });
  assert.equal(new DeckLibrary(freshFile).list().length, 1);
});

test('P2-19：没有归档文件时 clearAll 行为不变（不造空备份）', () => {
  const dir = tmpDir('clear-archive-none');
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, JSON.stringify([rec(2)]));
  const store = new MatchStore(file);
  assert.equal(store.clearAll(), 1);
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.archive.pre-clear-')),
    false,
  );
});
