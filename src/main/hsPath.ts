import path from 'node:path';

/** 本模块拼的全是 Windows 盘符/System32 路径；固定用 win32 语义，避免在
 * 非 Windows 机器上（离线回放、跑测试）产出混合分隔符。 */
const winPath = path.win32;

export const HS_INSTALL_CANDIDATES = [
  'C:\\Program Files (x86)\\Hearthstone',
  'C:\\Program Files\\Hearthstone',
  'D:\\Program Files (x86)\\Hearthstone',
  'D:\\Hearthstone',
  'E:\\Hearthstone',
] as const;

export function isHsInstallDir(dir: string, exists: (p: string) => boolean): boolean {
  return exists(winPath.join(dir, 'Hearthstone.exe')) || exists(winPath.join(dir, 'Logs'));
}

/** 自定义路径优先，再跟默认盘符候选 */
export function hsInstallCandidates(customPath: string | undefined): string[] {
  const custom = customPath?.trim();
  return custom ? [custom, ...HS_INSTALL_CANDIDATES] : [...HS_INSTALL_CANDIDATES];
}

/** 自定义路径优先；命中 Hearthstone.exe 或 Logs 即返回，都不中则空串 */
export function pickHsInstallDir(
  candidates: readonly string[],
  exists: (p: string) => boolean,
): string {
  for (const dir of candidates) {
    const trimmed = dir.trim();
    if (!trimmed) continue;
    try {
      if (isHsInstallDir(trimmed, exists)) return trimmed;
    } catch {
      /* 单条候选失败继续下一条 */
    }
  }
  return '';
}

/** tasklist /NH 输出是否含炉石进程（大小写不敏感） */
export function stdoutOrEmpty(stdout: string | null | undefined): string {
  return stdout || '';
}

export function hsProcessListedInTasklist(stdout: string): boolean {
  return stdout.toLowerCase().includes('hearthstone.exe');
}

/** watcher 已定位优先；否则安装目录下必须存在的 Logs */
export function resolveHsLogsDir(
  watcherLogsDir: string | undefined,
  hsInstallDir: string,
  exists: (p: string) => boolean,
): string {
  const watched = watcherLogsDir?.trim();
  if (watched) return watched;
  const hs = hsInstallDir.trim();
  if (!hs) return '';
  const candidate = winPath.join(hs, 'Logs');
  return exists(candidate) ? candidate : '';
}

export function hsLogsDirKnown(dir: string | undefined | null): dir is string {
  return !!dir;
}

export function hsPathIfKnown(dir: string | undefined | null): string | undefined {
  return hsLogsDirKnown(dir) ? dir : undefined;
}

export const HS_PROCESS_CHECK_MS = 8000;
export const HS_TASKLIST_TIMEOUT_MS = 5000;
export const HS_POWERSHELL_TIMEOUT_MS = 4000;

export function windowsSystem32Path(systemRoot: string | undefined, ...parts: string[]): string {
  return winPath.join(systemRoot || 'C:\\Windows', 'System32', ...parts);
}

export function tasklistExePath(systemRoot: string | undefined): string {
  return windowsSystem32Path(systemRoot, 'tasklist.exe');
}

export function powershellExePath(systemRoot: string | undefined): string {
  return windowsSystem32Path(systemRoot, 'WindowsPowerShell', 'v1.0', 'powershell.exe');
}

/** Windows 上炉石必须在跑才跟进程走；其它平台不拦（日志/OBS/overlay 共用） */
export function hsProcessAllowsAction(platform: string, hsProcessRunning: boolean): boolean {
  return platform !== 'win32' || hsProcessRunning;
}

export function hsProcessCheckAllowed(
  platform: string,
  isQuitting: boolean,
  inFlight: boolean,
): boolean {
  return platform === 'win32' && !isQuitting && !inFlight;
}

export function overlayDisplaySyncAllowed(
  platform: string,
  inFlight: boolean,
  isQuitting: boolean,
): boolean {
  return platform === 'win32' && !inFlight && !isQuitting;
}

/**
 * 跟屏探测（PowerShell + Add-Type）的节流 TTL（M-03）：只在炉石进程状态变化 / display 事件时
 * 强制跟屏，其余时刻至少隔这么久才允许再探一次，且悬浮层根本不显示时不探。
 */
export const HS_DISPLAY_SYNC_TTL_MS = 60_000;

/**
 * 本次是否该 spawn PowerShell 找炉石窗口：
 * - 炉石没在跑 / 悬浮层不需要显示 → 不探（跟屏只服务可见的悬浮层）；
 * - force（进程刚起 / 显示器变化）→ 探；否则距上次成功探测超过 TTL 才探。
 */
export function overlayDisplaySyncDue(opts: {
  hsRunning: boolean;
  overlayWanted: boolean;
  force: boolean;
  lastSyncAt: number;
  now: number;
  ttlMs?: number;
}): boolean {
  if (!opts.hsRunning || !opts.overlayWanted) return false;
  if (opts.force) return true;
  return (
    opts.lastSyncAt <= 0 || opts.now - opts.lastSyncAt >= (opts.ttlMs ?? HS_DISPLAY_SYNC_TTL_MS)
  );
}

export function overlayHsCenterCallbackOk(error: unknown, isQuitting: boolean): boolean {
  return !error && !isQuitting;
}

export function hsProcessErrorShouldAnnounce(alreadyErrored: boolean): boolean {
  return !alreadyErrored;
}

export function hsProcessExecFailed<T extends object>(error: T | null | undefined): error is T {
  return !!error;
}

export function hsProcessStateShouldBroadcast(
  running: boolean,
  lastRunning: boolean,
  hadDetectionError: boolean,
): boolean {
  return running !== lastRunning || hadDetectionError;
}

export function hsProcessJustExited(wasRunning: boolean, running: boolean): boolean {
  return wasRunning && !running;
}
