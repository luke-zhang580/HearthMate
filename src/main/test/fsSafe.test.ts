import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  BACKUP_USER_DATA_FILES,
  BACKUP_USER_DATA_TREES,
  BACKUP_MANIFEST_FORMAT,
  backupCopyUserDataTree,
  backupDigestOf,
  backupDestDir,
  backupDirStamp,
  backupStagingDir,
  backupOpenDialogOpts,
  backupCopyUserDataFiles,
  backupManifestJson,
  backupIpcCanceled,
  backupIpcFailed,
  backupIpcOk,
  BACKUP_MANIFEST_NOTE,
  relatedCardsJsonPaths,
  firestonePackJsonPaths,
  restoreUserDataFiles,
  userDataFile,
  userThenBundledJson,
  writeFileAtomic,
  writeJsonAtomic,
  readJsonArraySafe,
  readJsonObjectSafe,
} from '../fsSafe';
import { matchArchivePath } from '../stats';
import { PENDING_MATCHES_FILE } from '../pendingMatches';

function tmpDir(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'hm-fssafe-'));
}

test('writeFileAtomic: 覆盖已存在目标且不残留 tmp 文件', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'a.json');
  fs.writeFileSync(file, 'old');
  writeFileAtomic(file, 'new');
  assert.equal(fs.readFileSync(file, 'utf8'), 'new');
  const leftovers = fs.readdirSync(dir).filter((n) => n.endsWith('.tmp'));
  assert.deepEqual(leftovers, [], '不应残留临时文件');
});

test('writeFileAtomic: 目标目录不存在时自动创建', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'sub', 'deep', 'b.txt');
  writeFileAtomic(file, 'x');
  assert.equal(fs.readFileSync(file, 'utf8'), 'x');
});

test('writeJsonAtomic + readJsonArraySafe: 正常写读回环', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'list.json');
  writeJsonAtomic(file, [{ a: 1 }, { a: 2 }], 1);
  const back = readJsonArraySafe<{ a: number }>(file);
  assert.deepEqual(back, [{ a: 1 }, { a: 2 }]);
});

test('readJsonArraySafe: 瞬时 EIO 重试成功且不把合法文件改名为 corrupt', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'transient.json');
  fs.writeFileSync(file, '[{"ok":true}]');
  const mutableFs = require('node:fs') as { readFileSync: typeof fs.readFileSync };
  const original = mutableFs.readFileSync;
  let failed = false;
  mutableFs.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (!failed && String(target) === file) {
      failed = true;
      const error = new Error('transient EIO') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return (original as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  try {
    assert.deepEqual(readJsonArraySafe(file), [{ ok: true }]);
  } finally {
    mutableFs.readFileSync = original;
  }
  assert.equal(fs.existsSync(file), true);
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('同毫秒并发写同一文件：tmp 随机后缀不互相覆盖，末次写入生效', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'c.json');
  for (let i = 0; i < 20; i++) writeFileAtomic(file, `v${i}`);
  assert.equal(fs.readFileSync(file, 'utf8'), 'v19');
  assert.deepEqual(
    fs.readdirSync(dir).filter((n) => n.endsWith('.tmp')),
    [],
  );
});

test('readJsonArraySafe: 损坏 JSON 回退 fallback 并备份 .corrupt-* 文件', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'bad.json');
  fs.writeFileSync(file, '[{"a":1}');
  const back = readJsonArraySafe(file, [{ ok: true }]);
  assert.deepEqual(back, [{ ok: true }]);
  const backups = fs.readdirSync(dir).filter((n) => n.startsWith('bad.json.corrupt-'));
  assert.equal(backups.length, 1, '应把坏文件改名备份');
  assert.ok(!fs.existsSync(file), '原路径应已让位');
});

test('readJsonArraySafe: 根不是数组视为损坏（备份 + fallback）', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'obj.json');
  fs.writeFileSync(file, '{"not":"array"}');
  assert.deepEqual(readJsonArraySafe(file), []);
  assert.equal(fs.readdirSync(dir).filter((n) => n.startsWith('obj.json.corrupt-')).length, 1);
});

test('readJsonObjectSafe: 根为 null/数组回退 fallback；缺失文件不建备份', () => {
  const dir = tmpDir();
  const nullFile = path.join(dir, 'null.json');
  fs.writeFileSync(nullFile, 'null');
  assert.deepEqual(readJsonObjectSafe(nullFile, { d: 1 }), { d: 1 });

  const arrFile = path.join(dir, 'arr.json');
  fs.writeFileSync(arrFile, '[1,2]');
  assert.deepEqual(readJsonObjectSafe(arrFile, { d: 2 }), { d: 2 });

  const missing = path.join(dir, 'missing.json');
  assert.deepEqual(readJsonObjectSafe(missing, { d: 3 }), { d: 3 });
  assert.equal(fs.readdirSync(dir).filter((n) => n.includes('missing')).length, 0);
});

test('备份让位后可立即原子写回同一路径', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'store.json');
  fs.writeFileSync(file, '{corrupt');
  assert.deepEqual(readJsonArraySafe(file), []);
  writeJsonAtomic(file, [{ fresh: true }]);
  assert.deepEqual(readJsonArraySafe(file), [{ fresh: true }]);
});

function renameError(code: string): NodeJS.ErrnoException {
  const error = new Error(`mock rename ${code}`) as NodeJS.ErrnoException;
  error.code = code;
  return error;
}

test('writeFileAtomic: fsync EPERM 不把已写入打成失败', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'fsync.json');
  const mutableFs = require('node:fs') as { fsyncSync: typeof fs.fsyncSync };
  const original = mutableFs.fsyncSync;
  mutableFs.fsyncSync = (() => {
    const error = new Error('mock fsync EPERM') as NodeJS.ErrnoException;
    error.code = 'EPERM';
    throw error;
  }) as typeof fs.fsyncSync;
  try {
    writeFileAtomic(file, 'kept');
    assert.equal(fs.readFileSync(file, 'utf8'), 'kept');
  } finally {
    mutableFs.fsyncSync = original;
  }
});

test('writeFileAtomic: rename 提交后最终文件重开失败不误报回滚', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'committed.json');
  fs.writeFileSync(file, 'old');
  const mutableFs = require('node:fs') as { openSync: typeof fs.openSync };
  const original = mutableFs.openSync;
  mutableFs.openSync = ((target, flags, mode) => {
    if (String(target) === file && flags === 'r+') {
      const error = new Error('post-commit open failed') as NodeJS.ErrnoException;
      error.code = 'EIO';
      throw error;
    }
    return original(target, flags, mode);
  }) as typeof fs.openSync;
  try {
    assert.doesNotThrow(() => writeFileAtomic(file, 'new'));
    assert.equal(fs.readFileSync(file, 'utf8'), 'new');
  } finally {
    mutableFs.openSync = original;
  }
});

test('writeFileAtomic: Windows 短暂 rename 失败会有限重试后原子成功', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'retry.json');
  fs.writeFileSync(file, 'old');
  const mutableFs = require('node:fs') as { renameSync: typeof fs.renameSync };
  const original = mutableFs.renameSync;
  let attempts = 0;
  mutableFs.renameSync = ((from, to) => {
    if (String(to) === file && attempts++ < 2) throw renameError('EACCES');
    return original(from, to);
  }) as typeof fs.renameSync;
  try {
    writeFileAtomic(file, 'new');
    assert.equal(attempts, 3);
    assert.equal(fs.readFileSync(file, 'utf8'), 'new');
  } finally {
    mutableFs.renameSync = original;
  }
});

test('writeFileAtomic: rename 重试耗尽时抛错、保留旧目标且清理临时文件', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'preserve.json');
  fs.writeFileSync(file, 'old-complete');
  const mutableFs = require('node:fs') as { renameSync: typeof fs.renameSync };
  const original = mutableFs.renameSync;
  let attempts = 0;
  mutableFs.renameSync = ((from, to) => {
    if (String(to) === file) {
      attempts++;
      throw renameError('EPERM');
    }
    return original(from, to);
  }) as typeof fs.renameSync;
  try {
    assert.throws(() => writeFileAtomic(file, 'new-partial'), /mock rename EPERM/);
    assert.equal(attempts, 4, '重试次数必须有限');
    assert.equal(fs.readFileSync(file, 'utf8'), 'old-complete');
    assert.deepEqual(
      fs.readdirSync(dir).filter((name) => name.endsWith('.tmp')),
      [],
    );
  } finally {
    mutableFs.renameSync = original;
  }
});

test('backupDirStamp：去掉目录名非法的冒号与点；备份名单含 WAL、token，不再含已删除的清洗标记', () => {
  assert.equal(backupDirStamp('2026-08-15T06:10:00.123Z'), '2026-08-15T06-10-00-123Z');
  assert.equal(BACKUP_USER_DATA_FILES.includes('matches.json.wal'), true);
  assert.equal(BACKUP_USER_DATA_FILES.includes('decks.json.wal'), true);
  assert.equal(BACKUP_USER_DATA_FILES.includes('http-overlay.token'), true);
  // D 跨模块 4 / T-02：滚动归档与退出时 spill 的待重投队列同属战绩历史，必须进备份包
  assert.equal(BACKUP_USER_DATA_FILES.includes('matches.archive.jsonl'), true);
  assert.equal(BACKUP_USER_DATA_FILES.includes('pending-matches.json'), true);
  assert.equal(BACKUP_USER_DATA_FILES.includes('cloud-endpoints.json'), true);
  assert.deepEqual(BACKUP_USER_DATA_TREES, ['skins']);
  assert.equal(
    matchArchivePath(userDataFile('U', 'matches.json')),
    path.join('U', 'matches.archive.jsonl'),
    '白名单里的归档文件名必须与 MatchStore 实际写的一致',
  );
  assert.equal(PENDING_MATCHES_FILE, 'pending-matches.json');
  // M-01 / Q1(a)：首启清洗与 history-wiped-v1 标记整体删除，备份包不再写它
  assert.equal((BACKUP_USER_DATA_FILES as readonly string[]).includes('history-wiped-v1'), false);
  assert.equal((BACKUP_USER_DATA_FILES as readonly string[]).includes('package.json'), false);
});

test('userThenBundledJson / relatedCardsJsonPaths：用户目录优先；拒绝路径穿越', () => {
  assert.deepEqual(userThenBundledJson('U', 'A', 'meta-stats.json'), [
    path.join('U', 'meta-stats.json'),
    path.join('A', 'data', 'meta-stats.json'),
  ]);
  assert.deepEqual(userThenBundledJson('U', 'A', '../evil.json'), []);
  assert.deepEqual(userThenBundledJson('U', 'A', 'sub/meta.json'), []);
  assert.deepEqual(relatedCardsJsonPaths('U', 'A'), [
    path.join('U', 'cards', 'related-cards.json'),
    path.join('A', 'data', 'related-cards.json'),
  ]);
  assert.deepEqual(firestonePackJsonPaths('U', 'A'), [
    path.join('U', 'cards', 'firestone-pack.json'),
    path.join('A', 'data', 'firestone-pack.json'),
  ]);
});

test('userDataFile：单层名才拼接；拒绝穿越', () => {
  assert.equal(userDataFile('U', 'settings.json'), path.join('U', 'settings.json'));
  assert.equal(userDataFile('U', 'cards'), path.join('U', 'cards'));
  assert.throws(() => userDataFile('U', '../evil.json'));
  assert.throws(() => userDataFile('U', 'sub/meta.json'));
  assert.throws(() => userDataFile('U', ''));
});

test('backupDestDir / backupStagingDir：固定前缀，不拼用户输入到中间段', () => {
  assert.equal(
    backupDestDir('P', '2026-08-15T06-10-00-123Z'),
    path.join('P', 'hearthmate-backup-2026-08-15T06-10-00-123Z'),
  );
  assert.equal(backupStagingDir('P', 12, 99), path.join('P', '.hearthmate-backup-12-99.tmp'));
  assert.deepEqual(backupOpenDialogOpts(), {
    properties: ['openDirectory', 'createDirectory'],
  });
});

test('backupCopyUserDataFiles：只复制存在的用户文件', () => {
  const copied = backupCopyUserDataFiles(
    ['matches.json', 'missing.json', 'settings.json'],
    'U',
    'T',
    {
      exists: (p) => p.endsWith('matches.json') || p.endsWith('settings.json'),
      copy: () => undefined,
    },
  );
  assert.deepEqual(copied, ['matches.json', 'settings.json']);
});

test('backupManifestJson：含版本、文件列表与密钥提示', () => {
  const text = backupManifestJson({
    version: '0.9.0',
    createdAt: '2026-08-15T06:40:00.000Z',
    files: ['matches.json'],
  });
  const parsed = JSON.parse(text) as { version: string; files: string[]; note: string };
  assert.equal(parsed.version, '0.9.0');
  assert.deepEqual(parsed.files, ['matches.json']);
  assert.equal(parsed.note, BACKUP_MANIFEST_NOTE);
  assert.equal(text.endsWith('\n'), true);
  assert.equal((parsed as { format?: number }).format, BACKUP_MANIFEST_FORMAT);
  const digest = backupDigestOf('settings.json', Buffer.from('abc'));
  assert.equal(digest.bytes, 3);
  assert.equal(digest.sha256.length, 64);
  const withEntries = JSON.parse(
    backupManifestJson({
      version: '0.9.0',
      createdAt: '2026-08-15T06:40:00.000Z',
      files: ['settings.json'],
      entries: [digest],
    }),
  ) as { format: number; entries: (typeof digest)[] };
  assert.equal(withEntries.format, 2);
  assert.deepEqual(withEntries.entries, [digest]);
});

test('A08：backupCopyUserDataTree 复制 skins 树并返回 POSIX 相对路径', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-backup-tree-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const src = path.join(dir, 'user');
  const dest = path.join(dir, 'bak');
  fs.mkdirSync(path.join(src, 'skins', 'current'), { recursive: true });
  fs.writeFileSync(path.join(src, 'skins', 'current', 'bg-abc.png'), 'img');
  const copied = backupCopyUserDataTree('skins', src, dest, {
    exists: (p) => fs.existsSync(p),
    stat: (p) => fs.statSync(p),
    readdir: (p) => fs.readdirSync(p),
    mkdir: (p) => fs.mkdirSync(p, { recursive: true }),
    copy: (from, to) => fs.copyFileSync(from, to),
  });
  assert.deepEqual(copied, ['skins/current/bg-abc.png']);
  assert.equal(fs.readFileSync(path.join(dest, 'skins', 'current', 'bg-abc.png'), 'utf8'), 'img');
});

test('backupIpcCanceled / backupIpcOk / backupIpcFailed', () => {
  assert.deepEqual(backupIpcCanceled(['matches.json']), {
    ok: false,
    copied: ['matches.json'],
    error: 'cancel',
  });
  assert.deepEqual(backupIpcOk(['settings.json'], 'D:\\bak'), {
    ok: true,
    copied: ['settings.json'],
    path: 'D:\\bak',
  });
  assert.deepEqual(backupIpcFailed(), { ok: false, copied: [], error: 'write' });
});

function mockPersistentReadFail(file: string): () => void {
  const mutableFs = require('node:fs') as { readFileSync: typeof fs.readFileSync };
  const original = mutableFs.readFileSync;
  mutableFs.readFileSync = ((target: fs.PathOrFileDescriptor, ...args: unknown[]) => {
    if (String(target) === file) {
      const error = new Error('persistent EBUSY') as NodeJS.ErrnoException;
      error.code = 'EBUSY';
      throw error;
    }
    return (original as (...values: unknown[]) => unknown)(target, ...args);
  }) as typeof fs.readFileSync;
  return () => {
    mutableFs.readFileSync = original;
  };
}

test('readJsonObjectSafe: I/O 读失败回调 onReadError 且保留原文件（不改名为 corrupt）', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'quality.json');
  const original = JSON.stringify({ version: 2, global: { '1001': 3 } });
  fs.writeFileSync(file, original);
  const restore = mockPersistentReadFail(file);
  const errors: unknown[] = [];
  try {
    assert.deepEqual(
      readJsonObjectSafe(file, { empty: true }, (error) => {
        errors.push(error);
      }),
      { empty: true },
    );
  } finally {
    restore();
  }
  assert.equal(errors.length, 1);
  assert.equal(fs.readFileSync(file, 'utf8'), original);
  assert.equal(
    fs.readdirSync(dir).some((name) => name.includes('.corrupt-')),
    false,
  );
});

test('readJsonObjectSafe: JSON 损坏不触发 onReadError（走 .corrupt 备份）', () => {
  const dir = tmpDir();
  const file = path.join(dir, 'bad-obj.json');
  fs.writeFileSync(file, '{not-json');
  let called = 0;
  assert.deepEqual(
    readJsonObjectSafe(file, { d: 1 }, () => {
      called++;
    }),
    { d: 1 },
  );
  assert.equal(called, 0);
  assert.equal(fs.readdirSync(dir).filter((n) => n.startsWith('bad-obj.json.corrupt-')).length, 1);
});

test('备份→恢复到空目录：只搬白名单文件；旧版备份包里的 history-wiped-v1 被容忍且不搬', () => {
  const src = tmpDir();
  const bak = tmpDir();
  const dest = tmpDir();
  fs.writeFileSync(path.join(src, 'matches.json'), '[{"ts":1}]');
  const copied = backupCopyUserDataFiles(BACKUP_USER_DATA_FILES, src, bak, {
    exists: (p) => fs.existsSync(p),
    copy: (a, b) => fs.copyFileSync(a, b),
  });
  assert.deepEqual(copied, ['matches.json']);
  // 模拟旧版本产出的备份包：多一个已废弃的标记文件
  fs.writeFileSync(path.join(bak, 'history-wiped-v1'), '1\nrestored\n');

  const restored = restoreUserDataFiles(BACKUP_USER_DATA_FILES, bak, dest, {
    exists: (p) => fs.existsSync(p),
    copy: (a, b) => fs.copyFileSync(a, b),
  });
  assert.deepEqual(restored, ['matches.json']);
  assert.equal(fs.readFileSync(path.join(dest, 'matches.json'), 'utf8'), '[{"ts":1}]');
  assert.equal(fs.existsSync(path.join(dest, 'history-wiped-v1')), false);
  assert.deepEqual(fs.readdirSync(dest), ['matches.json']);
});

test('mainIpcHandlers：首启清洗标记已整体删除；手动清除走备份先行；deck-lib 变更错误原样回传（源码锁）', () => {
  const repoRoot = path.join(__dirname, '..', '..', '..');
  const src = fs.readFileSync(path.join(repoRoot, 'src', 'main', 'mainIpcHandlers.ts'), 'utf8');
  const boot = fs.readFileSync(
    path.join(repoRoot, 'src', 'main', 'mainBoot', 'bootStores.ts'),
    'utf8',
  );
  assert.doesNotMatch(src, /history-wiped|HistoryWiped/);
  assert.doesNotMatch(boot, /history-wiped|clearAll\(\)|clearCompletedRuns/);
  // 确认框只剩渲染层的 modal 一道（UI 规范 §4.3），主进程这条路径直接冲刷 → 备份 → 清空
  assert.match(
    src,
    /handleIpc\('clear-matches'[\s\S]*?runClearMatchesAfterFlush[\s\S]*?runClearMatches/,
  );
  const clearBody = src.slice(src.indexOf("handleIpc('clear-matches'"));
  assert.doesNotMatch(
    clearBody.slice(0, clearBody.indexOf("handleIpc('", 10)),
    /showMessageBox/,
    'clear-matches 不得再弹原生确认框：渲染层已经确认过一遍了',
  );
  assert.match(src, /handleIpc\('deck-lib-update'[\s\S]*?ipcErr\(ipcCaughtError\(err\)\)/);
  assert.match(src, /handleIpc\('deck-lib-delete'[\s\S]*?ipcErr\(ipcCaughtError\(err\)\)/);
});
