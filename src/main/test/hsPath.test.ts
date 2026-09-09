import test from 'node:test';
import assert from 'node:assert/strict';
import {
  hsInstallCandidates,
  HS_INSTALL_CANDIDATES,
  HS_POWERSHELL_TIMEOUT_MS,
  HS_PROCESS_CHECK_MS,
  HS_TASKLIST_TIMEOUT_MS,
  hsLogsDirKnown,
  hsPathIfKnown,
  hsProcessAllowsAction,
  hsProcessCheckAllowed,
  hsProcessErrorShouldAnnounce,
  hsProcessExecFailed,
  hsProcessJustExited,
  hsProcessListedInTasklist,
  hsProcessStateShouldBroadcast,
  isHsInstallDir,
  overlayDisplaySyncAllowed,
  overlayHsCenterCallbackOk,
  overlayDisplaySyncDue,
  HS_DISPLAY_SYNC_TTL_MS,
  pickHsInstallDir,
  powershellExePath,
  resolveHsLogsDir,
  stdoutOrEmpty,
  tasklistExePath,
  windowsSystem32Path,
} from '../hsPath';

test('isHsInstallDir：有 exe 或 Logs 即算安装目录', () => {
  const files = new Set(['D:\\Hearthstone\\Hearthstone.exe']);
  assert.equal(
    isHsInstallDir('D:\\Hearthstone', (p) => files.has(p)),
    true,
  );
  assert.equal(
    isHsInstallDir('E:\\Hearthstone', (p) => p.endsWith('\\Logs')),
    true,
  );
  assert.equal(
    isHsInstallDir('C:\\Nope', () => false),
    false,
  );
});

test('pickHsInstallDir：自定义优先；空串跳过；都不中返回空', () => {
  const files = new Set(['D:\\Hearthstone\\Logs']);
  const exists = (p: string) => files.has(p);
  assert.equal(
    pickHsInstallDir(['', 'D:\\Hearthstone', 'E:\\Hearthstone'], exists),
    'D:\\Hearthstone',
  );
  assert.equal(pickHsInstallDir(['C:\\Nope', 'E:\\Hearthstone'], exists), '');
  assert.equal(pickHsInstallDir(['  D:\\Hearthstone  '], exists), 'D:\\Hearthstone');
});

test('hsProcessListedInTasklist：大小写不敏感；缺进程为 false', () => {
  assert.equal(hsProcessListedInTasklist('Hearthstone.exe  1234 Console  1  200,000 K'), true);
  assert.equal(hsProcessListedInTasklist('HEARTHSTONE.EXE'), true);
  assert.equal(hsProcessListedInTasklist('notepad.exe'), false);
  assert.equal(hsProcessListedInTasklist(''), false);
});

test('resolveHsLogsDir：watcher 优先；否则必须存在的安装 Logs', () => {
  const files = new Set(['D:\\Hearthstone\\Logs']);
  const exists = (p: string) => files.has(p);
  assert.equal(
    resolveHsLogsDir('E:\\session\\Logs', 'D:\\Hearthstone', exists),
    'E:\\session\\Logs',
  );
  assert.equal(resolveHsLogsDir('  ', 'D:\\Hearthstone', exists), 'D:\\Hearthstone\\Logs');
  assert.equal(resolveHsLogsDir(undefined, 'C:\\Nope', exists), '');
  assert.equal(resolveHsLogsDir(undefined, '', exists), '');
  assert.equal(hsLogsDirKnown('E:\\session\\Logs'), true);
  assert.equal(hsLogsDirKnown(''), false);
  assert.equal(hsLogsDirKnown(undefined), false);
  assert.equal(hsPathIfKnown('D:\\Hearthstone'), 'D:\\Hearthstone');
  assert.equal(hsPathIfKnown(''), undefined);
  assert.equal(stdoutOrEmpty('Hearthstone.exe'), 'Hearthstone.exe');
  assert.equal(stdoutOrEmpty(''), '');
  assert.equal(stdoutOrEmpty(undefined), '');
});

test('hsInstallCandidates：自定义 trim 后插到默认盘符前', () => {
  assert.deepEqual(hsInstallCandidates(undefined), [...HS_INSTALL_CANDIDATES]);
  assert.deepEqual(hsInstallCandidates('  '), [...HS_INSTALL_CANDIDATES]);
  assert.equal(hsInstallCandidates('D:\\Custom')[0], 'D:\\Custom');
  assert.equal(hsInstallCandidates('D:\\Custom').length, HS_INSTALL_CANDIDATES.length + 1);
});

test('tasklistExePath：SystemRoot 缺省走 C:\\Windows\\System32', () => {
  assert.equal(tasklistExePath(undefined), 'C:\\Windows\\System32\\tasklist.exe');
  assert.equal(tasklistExePath('D:\\Win'), 'D:\\Win\\System32\\tasklist.exe');
  assert.equal(HS_PROCESS_CHECK_MS, 8000);
  assert.equal(HS_TASKLIST_TIMEOUT_MS, 5000);
});

test('powershellExePath / windowsSystem32Path：侧车编译与窗口探测共用 System32', () => {
  assert.equal(
    powershellExePath(undefined),
    'C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe',
  );
  assert.equal(
    powershellExePath('D:\\Win'),
    'D:\\Win\\System32\\WindowsPowerShell\\v1.0\\powershell.exe',
  );
  assert.equal(
    windowsSystem32Path(undefined, 'taskkill.exe'),
    'C:\\Windows\\System32\\taskkill.exe',
  );
  assert.equal(HS_POWERSHELL_TIMEOUT_MS, 4000);
});

test('hsProcessAllowsAction：仅 Windows 要求炉石在跑', () => {
  assert.equal(hsProcessAllowsAction('win32', false), false);
  assert.equal(hsProcessAllowsAction('win32', true), true);
  assert.equal(hsProcessAllowsAction('linux', false), true);
  assert.equal(hsProcessAllowsAction('darwin', false), true);
  assert.equal(hsProcessCheckAllowed('win32', false, false), true);
  assert.equal(hsProcessCheckAllowed('win32', true, false), false);
  assert.equal(hsProcessCheckAllowed('win32', false, true), false);
  assert.equal(hsProcessCheckAllowed('linux', false, false), false);
  assert.equal(overlayDisplaySyncAllowed('win32', false, false), true);
  assert.equal(overlayDisplaySyncAllowed('win32', true, false), false);
  assert.equal(overlayDisplaySyncAllowed('win32', false, true), false);
  assert.equal(overlayDisplaySyncAllowed('linux', false, false), false);
  assert.equal(overlayHsCenterCallbackOk(null, false), true);
  assert.equal(overlayHsCenterCallbackOk(new Error('x'), false), false);
  assert.equal(overlayHsCenterCallbackOk(null, true), false);
  assert.equal(hsProcessErrorShouldAnnounce(false), true);
  assert.equal(hsProcessErrorShouldAnnounce(true), false);
  assert.equal(hsProcessExecFailed(new Error('x')), true);
  assert.equal(hsProcessExecFailed(null), false);
  assert.equal(hsProcessExecFailed(undefined), false);
  assert.equal(hsProcessStateShouldBroadcast(true, false, false), true);
  assert.equal(hsProcessStateShouldBroadcast(true, true, false), false);
  assert.equal(hsProcessStateShouldBroadcast(true, true, true), true);
  assert.equal(hsProcessJustExited(true, false), true);
  assert.equal(hsProcessJustExited(true, true), false);
  assert.equal(hsProcessJustExited(false, false), false);
});

test('overlayDisplaySyncDue：炉石没跑 / 悬浮层不需要时不探；force 或 TTL 到期才探（M-03）', () => {
  const base = { hsRunning: true, overlayWanted: true, force: false, lastSyncAt: 1000, now: 2000 };
  assert.equal(HS_DISPLAY_SYNC_TTL_MS, 60_000);
  assert.equal(
    overlayDisplaySyncDue({ ...base, hsRunning: false, force: true }),
    false,
    '没跑不探',
  );
  assert.equal(
    overlayDisplaySyncDue({ ...base, overlayWanted: false, force: true }),
    false,
    '不显示不探',
  );
  assert.equal(
    overlayDisplaySyncDue({ ...base, force: true }),
    true,
    '进程刚起 / display 事件强制',
  );
  assert.equal(overlayDisplaySyncDue({ ...base, lastSyncAt: 0 }), true, '从未探过');
  assert.equal(overlayDisplaySyncDue(base), false, 'TTL 内不重复 spawn PowerShell');
  assert.equal(
    overlayDisplaySyncDue({ ...base, now: 1000 + HS_DISPLAY_SYNC_TTL_MS }),
    true,
    'TTL 到期',
  );
  assert.equal(overlayDisplaySyncDue({ ...base, ttlMs: 500 }), true, '自定义 TTL');
});
