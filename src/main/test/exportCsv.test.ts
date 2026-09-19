import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import fsDefault from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  MatchStore,
  MAX_RECORDS,
  matchArchivePath,
  matchRecordKey,
  matchesFilter,
  matchesToCsv,
  readMatchArchive,
  shouldEnqueueSidecarEnrichment,
  enqueuePendingSidecarEnrichment,
  partitionSidecarEnrichment,
  stampSidecarEnrichment,
  SIDECAR_ENRICH_MAX_AGE_MS,
  SIDECAR_ENRICH_PENDING_CAP,
} from '../stats';
import { MATCH_PAGE_DEFAULT_LIMIT, MATCH_PAGE_MAX_LIMIT } from '../../shared/matches.js';
import type { MatchRecord } from '../types';

test('matchesToCsv: 空数组只有表头且以 BOM 开头', () => {
  const csv = matchesToCsv([]);
  assert.ok(csv.startsWith('\ufeff'));
  const body = csv.slice(1);
  assert.equal(
    body.trim(),
    'time,gameType,formatType,myClass,oppClass,oppName,result,turns,durationSec,deckName,deckCode,coinPlay,bgPlace,bgRating,rankLeague,rankStars,rankLegend,note',
  );
});

test('matchesToCsv: 逗号/引号/中文正确转义', () => {
  const rec: MatchRecord = {
    ts: Date.UTC(2024, 0, 15, 12, 0, 0),
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    myClass: 'MAGE',
    oppClass: 'WARRIOR',
    oppName: '对手,名"字"',
    result: 'WON',
    turns: 8,
    durationSec: 600,
    deckName: '中文卡组,测试',
    deckCode: 'AAEB"xx"',
  };
  const csv = matchesToCsv([rec]);
  assert.ok(csv.startsWith('\ufeff'));
  assert.ok(csv.includes('"对手,名""字"""'));
  assert.ok(csv.includes('"中文卡组,测试"'));
  assert.ok(csv.includes('"AAEB""xx"""'));
  // D-33：时间列用本地时区（带偏移）而非 UTC，与按月分组同口径；解析回来仍是同一时刻
  const timeCell = csv.split('\n')[1]!.split(',')[0]!;
  assert.match(timeCell, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
  assert.equal(Date.parse(timeCell), Date.UTC(2024, 0, 15, 12, 0, 0));
});

test('matchesToCsv: 电子表格公式前缀按纯文本导出', () => {
  const csv = matchesToCsv([
    {
      ts: Date.UTC(2024, 0, 1),
      result: 'WON',
      turns: 1,
      durationSec: 1,
      deckName: '=HYPERLINK("https://evil.test")',
      oppName: '+CMD',
      deckCode: '@SUM(1,1)',
    },
  ]);
  assert.ok(csv.includes(`"'=HYPERLINK(""https://evil.test"")"`));
  assert.ok(csv.includes("'+CMD"));
  assert.ok(csv.includes(`"'@SUM(1,1)"`));
});

test('matchesToCsv: 控制字符或空白后的公式前缀仍强制纯文本', () => {
  const csv = matchesToCsv([
    {
      ts: 1,
      result: 'WON',
      turns: 1,
      durationSec: 1,
      oppName: '\t=CMD()',
      deckName: ' +SUM(1,1)',
      deckCode: '\r@IMPORTDATA("x")',
    },
  ]);
  assert.ok(csv.includes(`"'\t=CMD()"`));
  assert.ok(csv.includes(`"' +SUM(1,1)"`));
  assert.ok(csv.includes(`"'\r@IMPORTDATA(""x"")"`));
});

test('MatchStore: 非法 result 不进统计，只保留 WON/LOST/TIED', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-result-'));
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(
    file,
    JSON.stringify([
      { ts: 1, result: 'WON', turns: 1, durationSec: 1 },
      { ts: 2, result: 'HACKED', turns: 1, durationSec: 1 },
      { ts: 3, result: 'DRAW', turns: 1, durationSec: 1 },
      { ts: 4, result: 'LOST', turns: 1, durationSec: 1 },
      { ts: 5, result: 'TIED', turns: 1, durationSec: 1 },
    ]),
  );
  const store = new MatchStore(file);
  assert.deepEqual(
    store.list().map((r) => r.result),
    ['WON', 'LOST', 'TIED'],
  );
});

test('MatchStore: 根不是数组的存档回退为空并可继续追加', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-'));
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(file, 'null', 'utf8');

  const store = new MatchStore(file);
  assert.deepEqual(store.list(), []);
  store.append({ ts: 1, result: 'WON', turns: 5, durationSec: 60 });
  assert.equal(store.list().length, 1);

  // 小写入先落 append-only WAL，重开可读回
  const reloaded = new MatchStore(file);
  assert.equal(reloaded.list().length, 1);
  assert.equal(reloaded.list()[0].result, 'WON');
});

test('MatchStore: 快照持续 EIO 时只追加 WAL，不以空内存覆盖合法历史', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-read-eio-'));
  const file = path.join(dir, 'matches.json');
  const originalSnapshot = JSON.stringify([{ ts: 1, result: 'WON', turns: 1, durationSec: 1 }]);
  fs.writeFileSync(file, originalSnapshot);
  const mutableFs = require('node:fs') as { readFileSync: typeof fs.readFileSync };
  const originalRead = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (String(target) === file) {
      const error = new Error('persistent EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (originalRead as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  let store: MatchStore;
  try {
    store = new MatchStore(file);
  } finally {
    mutableFs.readFileSync = originalRead;
  }
  for (let i = 2; i <= 101; i++) {
    store!.append({ ts: i, result: 'LOST', turns: 1, durationSec: 1 });
  }
  assert.equal(fs.readFileSync(file, 'utf8'), originalSnapshot);
  const restored = new MatchStore(file).list();
  assert.equal(restored.length, 101);
  assert.equal(restored[0].ts, 1);
  assert.equal(restored.at(-1)?.ts, 101);
});

test('MatchStore: WAL 忽略崩溃半行并定期压缩为快照', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-wal-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append({ ts: 1, result: 'WON', turns: 1, durationSec: 1 });
  fs.appendFileSync(`${file}.wal`, '{"op":"append","rec":', 'utf8');
  const recovered = new MatchStore(file);
  assert.equal(recovered.list().length, 1);

  for (let i = 2; i <= 100; i++) {
    recovered.append({ ts: i, result: 'LOST', turns: 1, durationSec: 1 });
  }
  const snapshot = JSON.parse(fs.readFileSync(file, 'utf8')) as MatchRecord[];
  assert.equal(snapshot.length, 100, '100 个有效 WAL 操作触发快照压缩');
  assert.equal(fs.readFileSync(`${file}.wal`, 'utf8'), '');
});

test('MatchStore: WAL 合法 JSON 异型/未知操作不崩溃，合法记录原子保留', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-wal-schema-'));
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(
    `${file}.wal`,
    [
      JSON.stringify({
        op: 'append',
        rec: { ts: 1, sourceKey: 'a', result: 'WON', turns: 1, durationSec: 1 },
      }),
      'null',
      '[]',
      '{"op":"unknown"}',
      '',
    ].join('\n'),
  );
  const store = new MatchStore(file);
  assert.equal(store.list().length, 1);
  const repaired = fs.readFileSync(`${file}.wal`, 'utf8');
  assert.equal(repaired.trim().split(/\r?\n/).length, 1);
});

test('MatchStore: WAL 写失败不污染内存，相同 sourceKey 可重试', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-wal-retry-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  const mutableFs = fsDefault as unknown as { openSync: typeof fs.openSync };
  const original = mutableFs.openSync;
  let fail = true;
  mutableFs.openSync = ((target: fs.PathLike, flags: fs.OpenMode, mode?: fs.Mode) => {
    if (fail && String(target).endsWith('.wal') && flags === 'a') {
      fail = false;
      const err = new Error('denied') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return original(target, flags, mode);
  }) as typeof fs.openSync;
  const record: MatchRecord = {
    ts: 1,
    sourceKey: 'stable',
    result: 'WON',
    turns: 1,
    durationSec: 1,
  };
  try {
    assert.throws(() => store.appendUnique(record));
    assert.equal(store.list().length, 0);
  } finally {
    mutableFs.openSync = original;
  }
  assert.equal(store.appendUnique(record), true);
  assert.equal(new MatchStore(file).list().length, 1);
});

test('MatchStore: 相同 ts、不同 sourceKey 重放后均保留', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-same-ts-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append({ ts: 1, sourceKey: 'a', result: 'WON', turns: 1, durationSec: 1 });
  store.append({ ts: 1, sourceKey: 'b', result: 'LOST', turns: 2, durationSec: 2 });
  assert.equal(store.setNote('source:b', 'second'), true);
  assert.deepEqual(
    new MatchStore(file).list().map((record) => record.sourceKey),
    ['a', 'b'],
  );
  assert.deepEqual(
    new MatchStore(file).list().map((record) => record.note),
    [undefined, 'second'],
  );
});

test('MatchStore: 相同 sourceKey 的不同对局稳定分流，重复重放仍幂等', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-source-collision-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const first: MatchRecord = {
    ts: 1,
    sourceKey: 'collision',
    result: 'WON',
    turns: 1,
    durationSec: 1,
  };
  const second: MatchRecord = {
    ts: 2,
    sourceKey: 'collision',
    result: 'LOST',
    turns: 2,
    durationSec: 2,
  };
  assert.equal(store.appendUnique(first), true);
  assert.equal(store.appendUnique(second), true);
  assert.equal(store.appendUnique(second), false);
  assert.equal(store.list().length, 2);
  assert.notEqual(store.list()[0].sourceKey, store.list()[1].sourceKey);
});

test('MatchStore: 相同核心字段但时间/对手不同的 sourceKey 真碰撞不得合并', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-source-real-collision-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const base = {
    sourceKey: 'same-create-time',
    result: 'WON',
    turns: 8,
    durationSec: 300,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
  } as const;
  store.appendUnique({ ...base, ts: 1_000, oppName: 'First#1', deckCode: 'DECK_A' });
  store.appendUnique({ ...base, ts: 100_000, oppName: 'Second#2', deckCode: 'DECK_B' });
  assert.equal(store.list().length, 2);
  assert.deepEqual(
    store.list().map((record) => record.oppName),
    ['First#1', 'Second#2'],
  );
});

test('MatchStore: 缺身份的重放同时兼容多个碰撞候选时不得污染第一条', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-source-ambiguous-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const base = {
    sourceKey: 'ambiguous-family',
    result: 'WON',
    turns: 8,
    durationSec: 300,
    gameType: 'GT_RANKED',
  } as const;
  store.appendUnique({ ...base, ts: 1_000, oppName: 'First#1' });
  store.appendUnique({ ...base, ts: 2_000, oppName: 'Second#2' });
  store.appendUnique({
    ...base,
    ts: 1_500,
    myPlayed: [{ cardId: 'NEW', name: 'new', count: 1 }],
  });
  assert.equal(store.list().length, 3, '无法判定归属时应稳定分流为独立候选');
  assert.equal(store.list()[0].oppName, 'First#1');
  assert.equal(store.list()[0].myPlayed, undefined);
  assert.equal(store.list()[1].oppName, 'Second#2');
  assert.equal(store.list()[1].myPlayed, undefined);
});

test('MatchStore: sourceKey 同局晚到 gameType/format/bgHero 仍作为富集合并', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-late-stable-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.appendUnique({
    ts: 10_000,
    sourceKey: 'late-fields',
    result: 'WON',
    turns: 8,
    durationSec: 300,
    note: 'keep',
  });
  assert.equal(
    store.appendUnique({
      ts: 9_000,
      sourceKey: 'late-fields',
      result: 'WON',
      turns: 8,
      durationSec: 299,
      gameType: 'GT_BATTLEGROUNDS',
      formatType: 'FT_WILD',
      bgHeroCardId: 'BG_HERO_1',
    }),
    false,
  );
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0].gameType, 'GT_BATTLEGROUNDS');
  assert.equal(store.list()[0].bgHeroCardId, 'BG_HERO_1');
  assert.equal(store.list()[0].note, 'keep');
});

test('MatchStore: 碰撞分流后的同局时间漂移仍合并并保留笔记', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-collision-replay-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.appendUnique({
    ts: 1,
    sourceKey: 'collision-drift',
    result: 'WON',
    turns: 1,
    durationSec: 1,
  });
  store.appendUnique({
    ts: 10_000,
    sourceKey: 'collision-drift',
    result: 'LOST',
    turns: 2,
    durationSec: 200,
    note: 'keep',
  });
  assert.equal(
    store.appendUnique({
      ts: 9_000,
      sourceKey: 'collision-drift',
      result: 'LOST',
      turns: 2,
      durationSec: 199,
    }),
    false,
  );
  assert.equal(store.list().length, 2);
  assert.equal(store.list()[1].ts, 9_000);
  assert.equal(store.list()[1].note, 'keep');
});

test('MatchStore: deckCode 与战棋晚到字段作为富集信息合并', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-enrichment-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.appendUnique({
    ts: 1_000,
    sourceKey: 'enrich',
    result: 'WON',
    turns: 8,
    durationSec: 300,
    deckCode: 'AAEB-real',
    note: 'keep',
  });
  assert.equal(
    store.appendUnique({
      ts: 900,
      sourceKey: 'enrich',
      result: 'WON',
      turns: 8,
      durationSec: 299,
      scenarioId: 3459,
      bgPlace: 3,
    }),
    false,
  );
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0].deckCode, 'AAEB-real');
  assert.equal(store.list()[0].scenarioId, 3459);
  assert.equal(store.list()[0].bgPlace, 3);
  assert.equal(store.list()[0].note, 'keep');
});

test('MatchStore: 同局实时与 catchup 的时间漂移只更新一条并保留笔记', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-source-replay-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  assert.equal(
    store.appendUnique({
      ts: 10_000,
      sourceKey: 'same-game',
      result: 'WON',
      turns: 8,
      durationSec: 300,
      note: 'keep',
    }),
    true,
  );
  assert.equal(
    store.appendUnique({
      ts: 9_000,
      sourceKey: 'same-game',
      result: 'WON',
      turns: 8,
      durationSec: 299,
    }),
    false,
  );
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0].ts, 9_000);
  assert.equal(store.list()[0].note, 'keep');
  assert.equal(new MatchStore(file).list()[0].note, 'keep');
});

test('MatchStore: compact 快照已提交但 WAL 未清理时按 checkpoint 恢复', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-checkpoint-'));
  const file = path.join(dir, 'matches.json');
  const wal = `${file}.wal`;
  const all = Array.from({ length: 6_000 }, (_, i): MatchRecord => ({
    ts: i + 1,
    sourceKey: `match-${i + 1}`,
    result: i % 2 ? 'WON' : 'LOST',
    turns: 1,
    durationSec: 1,
  }));
  fs.writeFileSync(wal, all.map((rec) => JSON.stringify({ op: 'append', rec })).join('\n') + '\n');
  const store = new MatchStore(file);
  const internal = store as unknown as {
    records: MatchRecord[];
    compact(): void;
  };
  internal.records = all.slice(-5_000);

  const mutableFs = fsDefault as unknown as { renameSync: typeof fs.renameSync };
  const originalRename = mutableFs.renameSync;
  mutableFs.renameSync = ((oldPath: fs.PathLike, newPath: fs.PathLike) => {
    if (String(newPath) === wal) {
      const error = new Error('simulated crash before WAL publish') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return originalRename(oldPath, newPath);
  }) as typeof fs.renameSync;
  try {
    assert.throws(() => internal.compact(), /simulated crash/);
  } finally {
    mutableFs.renameSync = originalRename;
  }

  // 快照按 checkpoint 采信（5000 条），随后 D-01 升级路径把超出 2000 的部分归档后移出活动集
  const reopened = new MatchStore(file);
  const recovered = reopened.list();
  assert.equal(recovered.length, MAX_RECORDS);
  assert.equal(recovered[0].ts, 6_000 - MAX_RECORDS + 1);
  assert.equal(recovered.at(-1)?.ts, 6_000);
  // 被挤出的记录一条都不能少：构造阶段 4000 条 + 本次 3000 条 = 1..4000 与 1001..4000
  const archived = readMatchArchive(matchArchivePath(file)).map((r) => r.ts);
  assert.equal(archived.length, 4_000 + (5_000 - MAX_RECORDS));
  assert.deepEqual(archived.slice(0, 3), [1, 2, 3]);
  assert.equal(archived.at(-1), 6_000 - MAX_RECORDS);
});

test('MatchStore: 旧记录补 sourceKey 时保留用户笔记', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-legacy-note-'));
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(
    file,
    JSON.stringify([{ ts: 1_000, result: 'LOST', turns: 4, durationSec: 60, note: 'keep' }]),
    'utf8',
  );
  const store = new MatchStore(file);
  assert.equal(
    store.appendUnique({
      ts: 1_500,
      sourceKey: 'migrated',
      result: 'LOST',
      turns: 4,
      durationSec: 61,
    }),
    true,
  );
  assert.equal(store.list()[0].note, 'keep');
  assert.equal(new MatchStore(file).list()[0].note, 'keep');
});

test('MatchStore: 旧记录缺可选字段时补 sourceKey 与字段仍迁移且保留笔记', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-legacy-enrich-'));
  const file = path.join(dir, 'matches.json');
  fs.writeFileSync(
    file,
    JSON.stringify([{ ts: 1_000, result: 'WON', turns: 7, durationSec: 60, note: 'keep' }]),
  );
  const store = new MatchStore(file);
  store.appendUnique({
    ts: 1_500,
    sourceKey: 'legacy-enriched',
    result: 'WON',
    turns: 7,
    durationSec: 61,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    oppName: 'Opponent#1',
    deckCode: 'AAEB',
  });
  assert.equal(store.list().length, 1);
  assert.equal(store.list()[0].sourceKey, 'legacy-enriched');
  assert.equal(store.list()[0].note, 'keep');
});

test('MatchStore: 无 sourceKey 且同毫秒的不同记录 WAL 重放后均保留笔记', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-legacy-same-ts-wal-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  const first: MatchRecord = {
    ts: 1_000,
    result: 'WON',
    turns: 5,
    durationSec: 60,
    oppName: 'First#1',
  };
  const second: MatchRecord = {
    ts: 1_000,
    result: 'LOST',
    turns: 6,
    durationSec: 70,
    oppName: 'Second#2',
  };
  store.append(first);
  store.append(second);
  store.setNote(matchRecordKey(first), 'first note');
  store.setNote(matchRecordKey(second), 'second note');
  const restored = new MatchStore(file).list();
  assert.equal(restored.length, 2);
  assert.deepEqual(
    restored.map((record) => record.note),
    ['first note', 'second note'],
  );
});

test('MatchStore: WAL 半行后下一帧仍可独立恢复', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-wal-frame-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  fs.writeFileSync(`${file}.wal`, '{"op":"append","rec":', 'utf8');
  store.append({ ts: 2, result: 'WON', turns: 1, durationSec: 1 });
  assert.deepEqual(
    new MatchStore(file).list().map((record) => record.ts),
    [2],
  );
});

test('MatchStore: 满 2000 条后每局归档 1 条，快照仍按 WAL 阈值批量压缩', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-cap-batched-'));
  const file = path.join(dir, 'matches.json');
  const initial: MatchRecord[] = Array.from({ length: MAX_RECORDS }, (_, i) => ({
    ts: i + 1,
    result: 'WON',
    turns: 1,
    durationSec: 1,
  }));
  fs.writeFileSync(file, JSON.stringify(initial));
  const before = fs.readFileSync(file, 'utf8');
  const store = new MatchStore(file);
  store.append({ ts: MAX_RECORDS + 1, result: 'LOST', turns: 1, durationSec: 1 });
  store.append({ ts: MAX_RECORDS + 2, result: 'LOST', turns: 1, durationSec: 1 });
  assert.equal(fs.readFileSync(file, 'utf8'), before, '未到 WAL 阈值前不应重写整份快照');
  assert.equal(store.list().length, MAX_RECORDS, '活动集立即滚动');
  assert.deepEqual(
    readMatchArchive(matchArchivePath(file)).map((r) => r.ts),
    [1, 2],
    '被挤出的最旧记录已进归档',
  );
  const restored = new MatchStore(file).list();
  assert.equal(restored.length, MAX_RECORDS, 'WAL trim 记录重放后不重复归档');
  assert.deepEqual(
    readMatchArchive(matchArchivePath(file)).map((r) => r.ts),
    [1, 2],
  );
  assert.deepEqual(
    restored.slice(-2).map((record) => record.ts),
    [MAX_RECORDS + 1, MAX_RECORDS + 2],
  );
  assert.equal(restored[0].ts, 3);
});

test('MatchStore.page: 从最新记录向前分页且页内保持升序', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-page-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  for (let ts = 1; ts <= 5; ts++) {
    store.append({ ts, result: 'WON', turns: ts, durationSec: ts });
  }
  assert.deepEqual(
    store.page(0, 2).records.map((record) => record.ts),
    [4, 5],
  );
  assert.deepEqual(
    store.page(2, 2).records.map((record) => record.ts),
    [2, 3],
  );
  assert.equal(store.page(4, 2).total, 5);
  const summary = store.summary({ result: 'WON' });
  assert.equal(summary.total, 5);
  assert.equal(summary.w, 5);
  assert.equal(summary.months['1970-01']?.total, 5);
  assert.equal(summary.byCoin.play?.w ?? 0, 0);
  assert.equal(summary.byDuration.short?.total, 5);
  store.append({ ts: 6, result: 'TIED', turns: 1, durationSec: 0 });
  assert.equal(store.summary({ result: 'TIED' }).byDuration.short?.total, 1);
  assert.equal(store.page(0, 0).records.length, 1);
});

test('MatchStore.page: 游标 before 命中取其之前的记录，追加新局不错位；未命中回退 offset（R-28）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-cursor-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  for (let ts = 1; ts <= 5; ts++) {
    store.append({ ts, result: 'WON', turns: ts, durationSec: ts, sourceKey: `k${ts}` });
  }
  // 客户端持有最新两条 [4,5]；两页之间又落库一局
  const first = store.page(0, 2);
  assert.deepEqual(
    first.records.map((r) => r.ts),
    [4, 5],
  );
  const cursor = matchRecordKey(first.records[0]);
  store.append({ ts: 6, result: 'LOST', turns: 6, durationSec: 6, sourceKey: 'k6' });
  // 纯 offset 会把窗口推成 [3,4]（4 重复、2 被跳过）；游标命中则严格是 [2,3]
  assert.deepEqual(
    store.page(2, 2).records.map((r) => r.ts),
    [3, 4],
  );
  const next = store.page(2, 2, undefined, cursor);
  assert.deepEqual(
    next.records.map((r) => r.ts),
    [2, 3],
  );
  assert.equal(next.total, 6);
  // 旧记录（无 sourceKey）也可用 ts:<ts> 形式做游标
  store.append({ ts: 7, result: 'WON', turns: 7, durationSec: 7 });
  assert.deepEqual(
    store.page(0, 1, undefined, 'ts:7').records.map((r) => r.ts),
    [6],
  );
  // 游标配合服务端筛选：只在筛选后的集合里定位
  assert.deepEqual(
    store.page(0, 5, { result: 'WON' }, 'source:k4').records.map((r) => r.ts),
    [1, 2, 3],
  );
  // 未命中（记录已归档 / 键漂移）：回退到 offset 倒数语义
  assert.deepEqual(
    store.page(2, 2, undefined, 'source:nope').records.map((r) => r.ts),
    [4, 5],
  );
  // 游标指向最旧一条：没有更早记录，返回空页而非回退
  assert.deepEqual(store.page(0, 2, undefined, 'source:k1').records, []);
});

test('MatchStore.page/summary: 服务端筛选、全量 facets、byDeck 跟随筛选与连胜', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-filter-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.append({
    ts: 1,
    result: 'LOST',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_BATTLEGROUNDS',
    myClass: 'MAGE',
    deckCode: 'A',
  });
  store.append({
    ts: 2,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_RANKED',
    myClass: 'HUNTER',
    deckCode: 'A',
  });
  store.append({
    ts: 3,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_RANKED',
    myClass: 'HUNTER',
    deckCode: 'B',
  });
  store.append({
    ts: 4,
    result: 'LOST',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_BATTLEGROUNDS',
    myClass: 'MAGE',
    deckCode: 'C',
  });
  assert.deepEqual(
    store.page(0, 20, { gameType: 'GT_RANKED' }).records.map((record) => record.ts),
    [2, 3],
  );
  const summary = store.summary({ gameType: 'GT_RANKED' });
  assert.equal(summary.total, 2);
  assert.deepEqual(summary.facets.gameTypes, ['GT_BATTLEGROUNDS', 'GT_RANKED']);
  assert.deepEqual(summary.facets.myClasses, ['HUNTER', 'MAGE']);
  assert.ok(Array.isArray(summary.facets.formatTypes));
  assert.ok(Array.isArray(summary.facets.months));
  assert.ok(Array.isArray(summary.facets.oppClasses));
  assert.deepEqual(summary.byDeckList.A, summary.byDeck.A);
  assert.equal(summary.deckListKeys.A, 'A');
  // byDeck 与 byClass 同口径（筛选后）：A 的战棋败局不计入，只在战棋出现的 C 不出现
  assert.deepEqual(summary.byDeck.A, { w: 1, l: 0, tied: 0, total: 1 });
  assert.deepEqual(summary.byDeck.B, { w: 1, l: 0, tied: 0, total: 1 });
  assert.equal(summary.byDeck.C, undefined);
  assert.deepEqual(summary.byDuration.short, { w: 2, l: 0, tied: 0, total: 2 });
  assert.deepEqual(summary.streak, { result: 'WON', count: 2 });
  assert.equal(summary.firstTs, 2);
  assert.equal(summary.lastTs, 3);
  store.append({
    ts: 5,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    coinPlay: 'play',
  });
  store.append({
    ts: 6,
    result: 'LOST',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_RANKED',
    myClass: 'MAGE',
    coinPlay: 'coin',
  });
  assert.equal(store.summary({ gameType: 'GT_RANKED', coinPlay: 'play' }).total, 1);
  assert.equal(store.page(0, 20, { coinPlay: 'coin' }).records[0]?.ts, 6);
  assert.deepEqual(store.summary({ gameType: 'GT_RANKED' }).byCoin.play, {
    w: 1,
    l: 0,
    tied: 0,
    total: 1,
  });
  assert.deepEqual(store.summary({ gameType: 'GT_RANKED' }).byCoin.coin, {
    w: 0,
    l: 1,
    tied: 0,
    total: 1,
  });
  // 无筛选调用（卡组库按卡组胜率的默认路径）行为不变：全量累计
  const unfiltered = store.summary();
  assert.deepEqual(unfiltered.byDeck.A, { w: 1, l: 1, tied: 0, total: 2 });
  assert.deepEqual(unfiltered.byDeck.C, { w: 0, l: 1, tied: 0, total: 1 });
});

test('MatchStore.summary: 结果筛选不删除中间败局后伪造连胜', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-streak-filter-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.append({ ts: 1, result: 'WON', turns: 1, durationSec: 1 });
  store.append({ ts: 2, result: 'LOST', turns: 1, durationSec: 1 });
  store.append({ ts: 3, result: 'WON', turns: 1, durationSec: 1 });
  assert.deepEqual(store.summary({ result: 'WON' }).streak, { result: 'WON', count: 1 });
});

test('MatchStore.summary: 用户字段不能经 __proto__/constructor 污染聚合对象', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-summary-keys-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.append({
    ts: 1,
    result: 'WON',
    turns: 1,
    durationSec: 1,
    gameType: 'GT_BATTLEGROUNDS',
    myClass: '__proto__',
    oppClass: 'constructor',
    deckCode: '__proto__',
    bgHeroCardId: '__proto__',
  });
  const summary = store.summary();
  assert.equal(summary.byClass['__proto__'].total, 1);
  assert.equal(summary.vsClass['constructor'].total, 1);
  assert.equal(summary.byDeck['__proto__'].total, 1);
  assert.equal(summary.bg.heroes['__proto__'].games, 1);
  assert.equal((Object.prototype as { total?: number }).total, undefined);
});

test('MatchStore.clearAll: 写盘成功后内存与磁盘均为空', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-clear-ok-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append({ ts: 1, result: 'WON', turns: 1, durationSec: 1 });
  store.append({ ts: 2, result: 'LOST', turns: 1, durationSec: 1 });
  assert.equal(store.clearAll(), 2);
  assert.equal(store.list().length, 0);
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), []);
  assert.equal(new MatchStore(file).list().length, 0);
});

test('MatchStore.clearAll: 写盘失败时内存与磁盘均保留原纪录', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-clear-fail-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.append({ ts: 1, result: 'WON', turns: 1, durationSec: 1 });
  const mutableFs = fsDefault as unknown as { writeFileSync: typeof fs.writeFileSync };
  const original = mutableFs.writeFileSync;
  mutableFs.writeFileSync = ((target, ...args) => {
    if (String(target).includes('matches.json') && String(target).includes('.tmp')) {
      const err = new Error('denied') as NodeJS.ErrnoException;
      err.code = 'EACCES';
      throw err;
    }
    return original.call(mutableFs, target, ...args);
  }) as typeof fs.writeFileSync;
  try {
    assert.throws(() => store.clearAll());
    assert.equal(store.list().length, 1, '写盘失败不得清内存');
  } finally {
    mutableFs.writeFileSync = original;
  }
  assert.equal(new MatchStore(file).list().length, 1, '磁盘旧纪录必须仍在');
});

test('MatchStore: 旧记录同毫秒时以完整指纹生成稳定笔记键', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-match-legacy-keys-'));
  const file = path.join(dir, 'matches.json');
  const first: MatchRecord = { ts: 7, result: 'WON', turns: 1, durationSec: 10 };
  const second: MatchRecord = { ts: 7, result: 'LOST', turns: 2, durationSec: 20 };
  fs.writeFileSync(file, JSON.stringify([first, second]), 'utf8');
  const store = new MatchStore(file);
  const [left, right] = store.list();
  const leftKey = matchRecordKey(left);
  const rightKey = matchRecordKey(right);
  assert.notEqual(leftKey, rightKey);
  assert.equal(store.setNote(leftKey, 'first'), true);
  assert.equal(store.setNote(rightKey, 'second'), true);
  const reloaded = new MatchStore(file).list();
  assert.deepEqual(
    reloaded.map((record) => record.note),
    ['first', 'second'],
  );
});

test('shouldEnqueueSidecarEnrichment：<10min 且缺字段才登记', () => {
  const now = 1_000_000;
  assert.equal(shouldEnqueueSidecarEnrichment({ endedAt: now - 60_000, now, kind: 'bg' }), true);
  assert.equal(
    shouldEnqueueSidecarEnrichment({
      endedAt: now - 60_000,
      now,
      kind: 'bg',
      bgRating: 4500,
    }),
    false,
  );
  assert.equal(
    shouldEnqueueSidecarEnrichment({ endedAt: now - 11 * 60_000, now, kind: 'bg' }),
    false,
  );
  assert.equal(
    shouldEnqueueSidecarEnrichment({ endedAt: now - 60_000, now, kind: 'ladder' }),
    true,
  );
  assert.equal(
    shouldEnqueueSidecarEnrichment({
      endedAt: now - 60_000,
      now,
      kind: 'ladder',
      rank: { league: 1, stars: 2 },
    }),
    false,
  );
});

test('enqueuePendingSidecarEnrichment：同 id 不重复，超上限丢最旧', () => {
  const first = enqueuePendingSidecarEnrichment([], { key: 'a' });
  const again = enqueuePendingSidecarEnrichment(first, { key: 'a' });
  assert.equal(again.length, 1);
  const filled = Array.from({ length: SIDECAR_ENRICH_PENDING_CAP }, (_, i) => ({ key: `k${i}` }));
  const overflow = enqueuePendingSidecarEnrichment(filled, { key: 'newest' });
  assert.equal(overflow.length, SIDECAR_ENRICH_PENDING_CAP);
  assert.equal(overflow[0]?.key, 'k1');
  assert.equal(overflow[overflow.length - 1]?.key, 'newest');
});

test('MatchStore.patchMissingSidecar：只补缺失字段，幂等且不覆盖已有值', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-sidecar-patch-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  store.appendUnique({
    ts: 1000,
    sourceKey: 'bg-1',
    result: 'WON',
    turns: 8,
    durationSec: 600,
    gameType: 'GT_BATTLEGROUNDS',
  });
  store.appendUnique({
    ts: 2000,
    sourceKey: 'rank-1',
    result: 'LOST',
    turns: 10,
    durationSec: 700,
    gameType: 'GT_RANKED',
    rank: { league: 2, stars: 1 },
  });
  const bgKey = 'source:bg-1';
  const rankKey = 'source:rank-1';
  assert.equal(store.patchMissingSidecar(bgKey, { bgRating: 4500 }), true);
  assert.equal(store.list()[0]?.bgRating, 4500);
  assert.equal(store.patchMissingSidecar(bgKey, { bgRating: 9999 }), false, '已有值不覆盖');
  assert.equal(store.list()[0]?.bgRating, 4500);
  assert.equal(
    store.patchMissingSidecar(rankKey, { rank: { league: 0, stars: 0, legend: 40 } }),
    false,
  );
  assert.deepEqual(store.list()[1]?.rank, { league: 2, stars: 1 });
  assert.equal(store.patchMissingSidecar('source:missing', { bgRating: 1 }), false);

  const reloaded = new MatchStore(file);
  assert.equal(reloaded.list()[0]?.bgRating, 4500, 'WAL/快照重放后仍在');
  assert.deepEqual(reloaded.list()[1]?.rank, { league: 2, stars: 1 });
  assert.equal(reloaded.patchMissingSidecar(bgKey, { bgRating: 1 }), false);
});

test('page / summary / CSV 只基于活动集，归档不参与（D-01）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-active-only-'));
  const file = path.join(dir, 'matches.json');
  const store = new MatchStore(file);
  for (let i = 1; i <= MAX_RECORDS + 5; i++) {
    store.append({ ts: i, sourceKey: `k-${i}`, result: 'WON', turns: 1, durationSec: 1 });
  }
  assert.equal(store.summary().total, MAX_RECORDS, 'summary 不含归档');
  assert.equal(store.page(0, 10).total, MAX_RECORDS);
  assert.equal(matchesToCsv(store.list()).trim().split('\n').length, MAX_RECORDS + 1);
  assert.equal(readMatchArchive(store.archivePath()).length, 5);

  // 服务端夹紧口径：limit 上下界与缺省来自 shared/matches 常量
  assert.equal(store.page(0, 0).records.length, 1);
  assert.equal(store.page(0, 99_999).records.length, MATCH_PAGE_MAX_LIMIT);
  assert.equal(store.page(0, Number.NaN).records.length, MATCH_PAGE_DEFAULT_LIMIT);
});

test('R-18 summary().bg.places：8 格名次墙与其余 bg 字段同口径（全量活动集 + 同一遍筛选）', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-stats-bgplaces-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  const bg = (ts: number, bgPlace: number, gameType = 'GT_BATTLEGROUNDS') => ({
    ts,
    result: (bgPlace <= 4 ? 'WON' : 'LOST') as 'WON' | 'LOST',
    turns: 1,
    durationSec: 1,
    gameType,
    bgPlace,
  });
  for (const place of [1, 1, 3, 8]) store.append(bg(place * 10, place));
  // 战棋以外的对局不进名次墙
  store.append({ ts: 99, result: 'WON', turns: 1, durationSec: 1, gameType: 'GT_RANKED' });
  // 越界名次已被 append 钳到 1..8，名次墙不会越界写
  store.append(bg(120, 12));
  const all = store.summary();
  assert.equal(all.bg.places?.length, 8, '固定 8 元素（第 1..8 名）');
  assert.deepEqual(all.bg.places, [2, 0, 1, 0, 0, 0, 0, 2]);
  assert.equal(
    all.bg.places!.reduce((a, b) => a + b, 0),
    all.bg.placeN,
    '名次墙总和 = placeN，两者同一遍循环产出',
  );
  assert.equal(all.bg.top1, 2);
  assert.equal(all.bg.top4, 3);
  // 与 bg.games / top4 一样受同一份筛选影响
  const filtered = store.summary({ result: 'LOST' });
  assert.deepEqual(filtered.bg.places, [0, 0, 0, 0, 0, 0, 0, 2]);
  assert.deepEqual(store.summary({ gameType: 'GT_RANKED' }).bg.places, [0, 0, 0, 0, 0, 0, 0, 0]);
});

test('P3：CSV 导出带上战棋名次 / 分数、段位与备注', () => {
  const csv = matchesToCsv([
    {
      ts: 1_700_000_000_000,
      result: 'WON',
      turns: 12,
      durationSec: 600,
      gameType: 'GT_BATTLEGROUNDS',
      bgPlace: 2,
      bgRating: 9200,
      note: '打得不错',
    },
    {
      ts: 1_700_000_100_000,
      result: 'LOST',
      turns: 8,
      durationSec: 300,
      gameType: 'GT_RANKED',
      rank: { league: 5, stars: 3 },
    },
    {
      ts: 1_700_000_200_000,
      result: 'WON',
      turns: 9,
      durationSec: 400,
      gameType: 'GT_RANKED',
      rank: { legend: 120 },
    },
  ]);
  const rows = csv.slice(1).trim().split('\n');
  const header = rows[0].split(',');
  const cell = (row: string, name: string): string => row.split(',')[header.indexOf(name)];
  assert.equal(cell(rows[1], 'bgPlace'), '2');
  assert.equal(cell(rows[1], 'bgRating'), '9200');
  assert.equal(cell(rows[1], 'note'), '打得不错');
  assert.equal(cell(rows[2], 'rankLeague'), '5');
  assert.equal(cell(rows[2], 'rankStars'), '3');
  assert.equal(cell(rows[2], 'rankLegend'), '');
  assert.equal(cell(rows[3], 'rankLegend'), '120');
  assert.equal(cell(rows[3], 'bgPlace'), '');
});

test('P2-20：补录队列出队与入队用同一个 10 分钟窗口，超时即弃', () => {
  const now = 1_700_000_000_000;
  const stamped = stampSidecarEnrichment({ key: 'a', kind: 'bg' }, now);
  assert.equal(stamped.enqueuedAt, now);
  // 已带时间戳的不被改写（重投 / 跨启动）
  assert.equal(stampSidecarEnrichment(stamped, now + 5_000).enqueuedAt, now);

  const queue = [
    stampSidecarEnrichment({ key: 'fresh', kind: 'bg' }, now - 60_000),
    stampSidecarEnrichment({ key: 'stale', kind: 'bg' }, now - 2 * 60 * 60_000),
    // 边界：恰好到窗口上限即算过期，与 shouldEnqueueSidecarEnrichment 的 >= 一致
    stampSidecarEnrichment({ key: 'edge', kind: 'ladder' }, now - SIDECAR_ENRICH_MAX_AGE_MS),
    { key: 'no-stamp', kind: 'bg' as const },
  ];
  const { live, expired } = partitionSidecarEnrichment(queue, now);
  assert.deepEqual(
    live.map((item) => item.key),
    ['fresh'],
  );
  assert.deepEqual(
    expired.map((item) => item.key),
    ['stale', 'edge', 'no-stamp'],
  );
  // 入队侧同一时刻的判定必须同向：两小时前的对局根本不该入队
  assert.equal(
    shouldEnqueueSidecarEnrichment({ endedAt: now - 2 * 60 * 60_000, now, kind: 'bg' }),
    false,
  );
});

test('matchesFilter：CSV 导出与 page / summary 共用一处筛选口径（U3）', () => {
  const rec = (patch: Partial<MatchRecord>): MatchRecord => ({
    ts: Date.UTC(2026, 0, 15, 12, 0, 0),
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    myClass: 'MAGE',
    oppClass: 'WARRIOR',
    oppName: '对手甲',
    result: 'WON',
    turns: 10,
    durationSec: 300,
    ...patch,
  });
  const won = rec({});
  const lost = rec({ result: 'LOST', myClass: 'DRUID' });

  // 空筛选 / 缺省筛选放行一切：导出 IPC 的无参调用靠这条维持老行为
  assert.equal(matchesFilter(won), true);
  assert.equal(matchesFilter(won, {}), true);
  assert.equal(matchesFilter(won, { result: '', myClass: '' }), true);

  assert.equal(matchesFilter(won, { result: 'WON' }), true);
  assert.equal(matchesFilter(lost, { result: 'WON' }), false);
  assert.equal(matchesFilter(lost, { myClass: 'DRUID', result: 'LOST' }), true);
  assert.equal(matchesFilter(lost, { myClass: 'DRUID', result: 'WON' }), false);
  assert.equal(matchesFilter(won, { oppName: '对手' }), true, '对手名是子串匹配');
  assert.equal(matchesFilter(won, { month: '2026-01' }), true);
  assert.equal(matchesFilter(won, { month: '2025-12' }), false);

  // 与 store.summary 同口径：同一份筛选下，CSV 行数 = summary.total
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-csv-filter-'));
  const store = new MatchStore(path.join(dir, 'matches.json'));
  store.append({ ...won, sourceKey: 'a' });
  store.append({ ...lost, sourceKey: 'b' });
  store.append({ ...rec({ result: 'TIED', sourceKey: 'c' }) });
  const filter = { result: 'WON' as const };
  const rows = store.list().filter((r) => matchesFilter(r, filter));
  assert.equal(rows.length, store.summary(filter).total);
  assert.equal(matchesToCsv(rows).trim().split('\n').length, rows.length + 1);
  assert.ok(rows.length < store.list().length, '筛选必须真的少于全量，否则这条断言不作数');
});
