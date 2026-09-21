/**
 * M8–M11 的行为测试：崩溃与恢复、拼写检查、IPC 错误码与外联限流、OBS 事件订阅。
 *
 * 这几条的共同点是「少了一行就完全无声」：错误码映射写反只会让渲染层显示得更详细
 * （看起来还更好），限流写反只是请求变多，源码正则锁全都抓不到。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  CARD_DETAILS_FETCH_MAX,
  CARD_DETAILS_FETCH_WINDOW_MS,
  RateLimiter,
  ipcCaughtError,
  ipcErrorCode,
} from '../ipcSchema';
import { rendererWebPreferences } from '../overlayPolicy';
import { autoLaunchNeedsWrite } from '../settingsSchema';
import {
  BACKUP_USER_DATA_FILES,
  backupRestoreStartDir,
  backupsDir,
  discoverBackupDirs,
  isBackupDirName,
  listCorruptBackups,
  restoreCanceled,
  restoreConfirmDialogOpts,
  restoreConfirmed,
  restoreFailed,
  restoreNotFound,
  restoreOk,
  restoreUserDataFiles,
} from '../fsSafe';
import { OBS_EVENT_SUBSCRIPTIONS } from '../obs';

/* ─────────────────────────── M9 ─────────────────────────── */

test('M9：三类窗口一律 spellcheck:false（Windows 会去 Google CDN 下词典）', () => {
  const prefs = rendererWebPreferences('/x/preload.js', true);
  assert.equal(prefs.spellcheck, false);
  assert.equal(prefs.sandbox, true);
  assert.equal(prefs.contextIsolation, true);
  assert.equal(prefs.nodeIntegration, false);
  assert.equal(prefs.devTools, false, '打包后关 DevTools');
  assert.equal(rendererWebPreferences('/x/preload.js', false).devTools, true);
});

/* ─────────────────────────── M10 ─────────────────────────── */

test('M10：ipcCaughtError 回稳定错误码，绝不把绝对路径漏给渲染层', () => {
  const enoent = Object.assign(
    new Error("ENOENT: no such file, open 'C:\\\\Users\\\\me\\\\x.json'"),
    {
      code: 'ENOENT',
    },
  );
  assert.equal(ipcCaughtError(enoent), 'notfound');
  assert.doesNotMatch(ipcCaughtError(enoent), /Users/, '路径不得出现在回执里');

  for (const [errno, code] of [
    ['EACCES', 'denied'],
    ['EPERM', 'denied'],
    ['ENOSPC', 'nospace'],
    ['EBUSY', 'busy'],
    ['EEXIST', 'write'],
  ] as const) {
    assert.equal(ipcCaughtError(Object.assign(new Error('x'), { code: errno })), code, errno);
  }

  // 主进程自定义的语义标识本身就是码，原样回传（渲染层据它分支）
  assert.equal(ipcCaughtError(new Error('deck-library-load-failed')), 'deck-library-load-failed');
  // 自由文本（含路径 / 冒号 / 空格）一律折叠成 fallback
  assert.equal(
    ipcCaughtError(new Error('settings load failed; refusing to overwrite /home/u/settings.json')),
    'error',
  );
  assert.equal(ipcCaughtError(new Error('Unexpected token < in JSON at position 3')), 'error');
  assert.equal(ipcCaughtError('not an error'), 'error');
  assert.equal(
    ipcCaughtError(new Error('EBADF: bad file descriptor, write'), 'write'),
    'write',
    '自定义 fallback',
  );
  // 单个小写词本身就是合法的码形态（不含路径），按码放行
  assert.equal(ipcCaughtError(new Error('boom')), 'boom');
  assert.equal(ipcErrorCode(new Error('a'.repeat(200))), 'error', '超长不得当成码');
});

test('M10：get-card-details 的外联有窗口限流，超额不发请求且窗口滚动后恢复', () => {
  const limiter = new RateLimiter(1000, 3);
  assert.equal(limiter.allow(0), true);
  assert.equal(limiter.allow(10), true);
  assert.equal(limiter.allow(20), true);
  assert.equal(limiter.allow(30), false, '窗口内超额');
  assert.equal(limiter.pending, 3, '被拒的不计入，否则窗口会被一直顶满');
  assert.equal(limiter.allow(1001), true, '最早一次滑出窗口后恢复');
  // 生产参数：悬浮层 hover 一路划过去也不该把上游当代理刷
  assert.ok(CARD_DETAILS_FETCH_MAX > 0 && CARD_DETAILS_FETCH_MAX <= 60);
  assert.ok(CARD_DETAILS_FETCH_WINDOW_MS >= 5_000);
});

/* ─────────────────────────── M11 ─────────────────────────── */

test('M11：OBS Identify 声明事件订阅掩码（本应用一条事件都不消费）', () => {
  assert.equal(OBS_EVENT_SUBSCRIPTIONS, 0);
  assert.equal(typeof OBS_EVENT_SUBSCRIPTIONS, 'number');
});

/* ─────────────────────────── M8 ─────────────────────────── */

test('M8：applyAutoLaunch 只在值变化时写登录项', () => {
  assert.equal(autoLaunchNeedsWrite({ openAtLogin: true }, { openAtLogin: true }), false);
  assert.equal(autoLaunchNeedsWrite({ openAtLogin: false }, { openAtLogin: true }), true);
  assert.equal(autoLaunchNeedsWrite({ openAtLogin: true }, { openAtLogin: false }), true);
  assert.equal(autoLaunchNeedsWrite(null, { openAtLogin: false }), true, '读不到就写一次');
  // 便携版：路径变了（换目录运行）也要重写；引号与大小写差异不算变
  assert.equal(
    autoLaunchNeedsWrite(
      { openAtLogin: true, path: '"C:\\\\App\\\\HearthMate.exe"' },
      { openAtLogin: true, path: 'c:\\\\app\\\\hearthmate.exe' },
    ),
    false,
  );
  assert.equal(
    autoLaunchNeedsWrite(
      { openAtLogin: true, path: 'C:\\\\Old\\\\HearthMate.exe' },
      { openAtLogin: true, path: 'C:\\\\New\\\\HearthMate.exe' },
    ),
    true,
  );
  // 非便携版不比对路径（系统回读值形态不可控）
  assert.equal(
    autoLaunchNeedsWrite({ openAtLogin: true, path: 'whatever' }, { openAtLogin: true }),
    false,
  );
});

test('M8：损坏残留可被发现并按目标归类（新→旧）', () => {
  const names = [
    'settings.json',
    'settings.json.corrupt-1700000000000',
    'settings.json.corrupt-1800000000000',
    'matches.json.corrupt-1750000000000',
    'decks.json',
    'notes.txt',
  ];
  const found = listCorruptBackups('/fake', () => names);
  assert.deepEqual(found, [
    {
      target: 'matches.json',
      backups: ['matches.json.corrupt-1750000000000'],
    },
    {
      target: 'settings.json',
      backups: ['settings.json.corrupt-1800000000000', 'settings.json.corrupt-1700000000000'],
    },
  ]);
  assert.deepEqual(
    listCorruptBackups('/fake', () => ['a.json']),
    [],
  );
  assert.deepEqual(
    listCorruptBackups('/fake', () => {
      throw new Error('EACCES');
    }),
    [],
    '读不到目录不得抛',
  );
  assert.equal(isBackupDirName('hearthmate-backup-2026-09-19T08-00-00-000Z'), true);
  assert.equal(isBackupDirName('random-folder'), false);
});

test('备份目录迁移：优先发现 userData/backups，并兼容旧根目录备份', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-backups-discovery-'));
  const userData = path.join(root, 'userData');
  const current = backupsDir(userData);
  const currentBackup = path.join(current, 'hearthmate-backup-2026-09-20');
  const legacyBackup = path.join(userData, 'hearthmate-backup-2026-09-19');
  fs.mkdirSync(currentBackup, { recursive: true });
  fs.mkdirSync(legacyBackup, { recursive: true });
  fs.mkdirSync(path.join(userData, 'unrelated'), { recursive: true });
  assert.deepEqual(discoverBackupDirs(userData), [currentBackup, legacyBackup]);
  assert.equal(backupRestoreStartDir(userData), userData);
  fs.rmSync(legacyBackup, { recursive: true, force: true });
  assert.deepEqual(discoverBackupDirs(userData), [currentBackup]);
  assert.equal(backupRestoreStartDir(userData), current);
  fs.rmSync(current, { recursive: true, force: true });
  assert.equal(backupRestoreStartDir(userData), userData);
  fs.rmSync(root, { recursive: true, force: true });
});

test('M8：从备份目录回填白名单文件，多余文件不搬；回执三态互不同形', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-restore-'));
  const backup = path.join(root, 'backup');
  const userData = path.join(root, 'userData');
  fs.mkdirSync(backup, { recursive: true });
  fs.mkdirSync(userData, { recursive: true });
  fs.writeFileSync(path.join(backup, 'matches.json'), '[1]');
  fs.writeFileSync(path.join(backup, 'settings.json'), '{"a":1}');
  // 旧版备份包里的废弃标记不在白名单内，必须原地不动
  fs.writeFileSync(path.join(backup, 'history-wiped-v1'), 'x');

  const restored = restoreUserDataFiles(BACKUP_USER_DATA_FILES, backup, userData, {
    exists: (p) => fs.existsSync(p),
    copy: (src, dest) => fs.copyFileSync(src, dest),
  });
  assert.deepEqual([...restored].sort(), ['matches.json', 'settings.json']);
  assert.equal(fs.readFileSync(path.join(userData, 'matches.json'), 'utf8'), '[1]');
  assert.equal(fs.existsSync(path.join(userData, 'history-wiped-v1')), false, '白名单外不搬');

  assert.deepEqual(restoreOk(restored), { ok: true, restored });
  assert.equal(restoreCanceled().error, 'cancel');
  assert.equal(restoreNotFound().error, 'empty');
  assert.equal(restoreFailed().error, 'write');
  fs.rmSync(root, { recursive: true, force: true });
});

test('M8：恢复确认框默认落在取消上（整份覆盖不可误点）', () => {
  const opts = restoreConfirmDialogOpts((_k, fallback) => fallback);
  assert.equal(opts.type, 'warning');
  assert.equal(opts.buttons.length, 2);
  assert.equal(opts.defaultId, 1, '默认按钮必须是取消');
  assert.equal(opts.cancelId, 1);
  assert.equal(restoreConfirmed(0), true);
  assert.equal(restoreConfirmed(1), false);
  assert.match(opts.detail, /重启/);
});
