import test from 'node:test';
import assert from 'node:assert/strict';
import {
  hsInstallCandidates,
  hsInstallDirsFromProductDb,
  detectHsInstallDirs,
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
  productDbPath,
  resolveHsLogsDir,
  stdoutOrEmpty,
  tasklistExePath,
  windowsSystem32Path,
} from '../hsPath';

test('isHsInstallDir：exe / Hearthstone_Data 即算；孤立 Logs 不算，Logs+Data 才算（L-15）', () => {
  const files = new Set(['D:\\Hearthstone\\Hearthstone.exe']);
  assert.equal(
    isHsInstallDir('D:\\Hearthstone', (p) => files.has(p)),
    true,
  );
  assert.equal(
    isHsInstallDir('F:\\Hearthstone', (p) => p.endsWith('\\Hearthstone_Data')),
    true,
  );
  assert.equal(
    isHsInstallDir('E:\\Hearthstone', (p) => p.endsWith('\\Logs')),
    false,
    '任何带 Logs 子目录的文件夹都不该被当成炉石',
  );
  assert.equal(
    isHsInstallDir('E:\\Hearthstone', (p) => p.endsWith('\\Logs') || p.endsWith('\\Data')),
    true,
  );
  assert.equal(
    isHsInstallDir('C:\\Nope', () => false),
    false,
  );
});

test('hsInstallDirsFromProductDb：从 product.db 二进制里扫出炉石路径（正斜杠归一、去重、排除 .exe/_Data）', () => {
  const db = Buffer.concat([
    Buffer.from([0x0a, 0x2a]),
    Buffer.from('C:/Program Files (x86)/Hearthstone'),
    Buffer.from([0x12, 0x05, 0x00]),
    Buffer.from('C:/Program Files (x86)/Hearthstone/Hearthstone.exe'),
    Buffer.from([0x1a]),
    Buffer.from('D:\\Games\\Hearthstone\\Hearthstone_Data'),
    Buffer.from([0x22]),
    Buffer.from('E:/Games/Overwatch'),
  ]);
  assert.deepEqual(hsInstallDirsFromProductDb(db), [
    'C:\\Program Files (x86)\\Hearthstone',
    'D:\\Games\\Hearthstone',
  ]);
  assert.deepEqual(hsInstallDirsFromProductDb(Buffer.alloc(0)), []);
  assert.equal(productDbPath(undefined), 'C:\\ProgramData\\Battle.net\\Agent\\product.db');
  assert.equal(productDbPath('D:\\PD'), 'D:\\PD\\Battle.net\\Agent\\product.db');
});

test('HS_INSTALL_CANDIDATES：前 5 个保持原序，其后覆盖 C–Z 盘符常见布局且不重复', () => {
  assert.deepEqual(HS_INSTALL_CANDIDATES.slice(0, 5), [
    'C:\\Program Files (x86)\\Hearthstone',
    'C:\\Program Files\\Hearthstone',
    'D:\\Program Files (x86)\\Hearthstone',
    'D:\\Hearthstone',
    'E:\\Hearthstone',
  ]);
  assert.ok(HS_INSTALL_CANDIDATES.includes('F:\\Games\\Hearthstone'));
  assert.ok(HS_INSTALL_CANDIDATES.includes('Z:\\Program Files\\Hearthstone'));
  assert.equal(new Set(HS_INSTALL_CANDIDATES).size, HS_INSTALL_CANDIDATES.length);
  // 自定义路径去空白后排最前，并对默认候选去重（大小写不敏感）
  const list = hsInstallCandidates(' c:\\program files\\hearthstone ');
  assert.equal(list[0], 'c:\\program files\\hearthstone');
  assert.equal(list.filter((d) => d.toLowerCase() === 'c:\\program files\\hearthstone').length, 1);
  assert.deepEqual(hsInstallCandidates(undefined), [...HS_INSTALL_CANDIDATES]);
});

test('pickHsInstallDir：自定义优先；空串跳过；静态候选全落空才读 product.db 兜底（L-15）', () => {
  const files = new Set(['D:\\Hearthstone\\Logs', 'D:\\Hearthstone\\Data']);
  const exists = (p: string) => files.has(p);
  let detectCalls = 0;
  const detect = (): string[] => {
    detectCalls++;
    return ['Q:\\Steam\\Hearthstone'];
  };
  assert.equal(
    pickHsInstallDir(['', 'D:\\Hearthstone', 'E:\\Hearthstone'], exists, detect),
    'D:\\Hearthstone',
  );
  assert.equal(detectCalls, 0, '静态候选命中时不读 product.db');
  assert.equal(pickHsInstallDir(['C:\\Nope', 'E:\\Hearthstone'], exists, detect), '');
  assert.equal(detectCalls, 1, '全落空才读一次');
  assert.equal(pickHsInstallDir(['  D:\\Hearthstone  '], exists, detect), 'D:\\Hearthstone');

  // 兜底命中：product.db 里的目录经同一套 isHsInstallDir 校验
  const q = new Set(['Q:\\Steam\\Hearthstone\\Hearthstone.exe']);
  assert.equal(
    pickHsInstallDir(['C:\\Nope'], (p) => q.has(p), detect),
    'Q:\\Steam\\Hearthstone',
  );
  // 探测到但校验不过 → 仍返回空串
  assert.equal(
    pickHsInstallDir(['C:\\Nope'], () => false, detect),
    '',
  );
});

test('detectHsInstallDirs：读盘失败退化成空数组，不抛到调用方（L-15）', () => {
  assert.deepEqual(
    detectHsInstallDirs(() => {
      const err = new Error('nope') as NodeJS.ErrnoException;
      err.code = 'ENOENT';
      throw err;
    }, 'C:\\PD'),
    [],
  );
  const seen: string[] = [];
  assert.deepEqual(
    detectHsInstallDirs((p) => {
      seen.push(p);
      return Buffer.from('junk C:/Games/Hearthstone junk');
    }, 'D:\\PD'),
    ['C:\\Games\\Hearthstone'],
  );
  assert.deepEqual(seen, ['D:\\PD\\Battle.net\\Agent\\product.db']);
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
